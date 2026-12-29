use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;
use std::{fmt, ops::Deref, str::FromStr};

use crypto::{PublicKey, Signature};
use nonempty::NonEmpty;
use radicle_cob::{Embed, ObjectId, TypeName};
use radicle_oid::ObjectFormat;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cob::store::access::WriteAs;
use crate::git;
use crate::git::Oid;
use crate::identity::doc::{Doc, MAX_DELEGATES};
use crate::node::NodeId;
use crate::storage;
use crate::{
    cob,
    cob::{
        ActorId, Timestamp, Uri, op, store,
        store::{Cob, CobAction, Transaction},
    },
    identity::{
        Did,
        doc::{DocError, RepoId},
    },
    storage::{ReadRepository, RepositoryError, WriteRepository},
};

use super::{Author, EntryId};

/// Type name of an identity proposal.
pub static TYPENAME: LazyLock<TypeName> =
    LazyLock::new(|| FromStr::from_str("xyz.radicle.id").expect("type name is valid"));

/// Maximum number of distinct namespaces collected by [`Identity::discover_namespaces`].
pub const DISCOVER_NAMESPACE_LIMIT: usize = MAX_DELEGATES * 2;

/// Maximum number of operations loaded by [`Identity::discover_namespaces`].
pub const DISCOVER_OPERATION_LIMIT: usize = DISCOVER_NAMESPACE_LIMIT * 2;

/// Identity operation.
pub type Op = cob::Op<Action>;

/// Identifier for an identity revision.
pub type RevisionId = EntryId;

pub type IdentityStream<'a> = cob::stream::Stream<'a, Action>;

impl<'a> IdentityStream<'a> {
    pub fn init(identity: ObjectId, store: &'a storage::git::Repository) -> Self {
        let history = cob::stream::CobRange::new(&TYPENAME, &identity);
        Self::new(store, history, TYPENAME.clone())
    }
}

/// Proposal operation.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Action {
    #[serde(rename = "revision")]
    Revision {
        /// Short summary of changes.
        title: cob::Title,
        /// Longer comment on proposed changes.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        description: String,
        /// Blob identifier of the document included in this action as an embed.
        /// Hence, we do not include it as a parent of this action in [`CobAction`].
        blob: Oid,
        /// Parent revision that this revision replaces.
        parent: Option<RevisionId>,
        /// Signature over the revision blob.
        #[serde(with = "signature")]
        signature: Signature,
    },
    RevisionEdit {
        /// The revision to edit.
        revision: RevisionId,
        /// Short summary of changes.
        title: cob::Title,
        /// Longer comment on proposed changes.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        description: String,
    },
    #[serde(rename = "revision.accept")]
    RevisionAccept {
        revision: RevisionId,
        /// Signature over the blob.
        #[serde(with = "signature")]
        signature: Signature,
    },
    #[serde(rename = "revision.reject")]
    RevisionReject { revision: RevisionId },
    #[serde(rename = "revision.redact")]
    RevisionRedact { revision: RevisionId },
}

impl CobAction for Action {
    fn try_for_each_oid<E>(&self, check: impl Fn(&git::Oid) -> Result<(), E>) -> Result<(), E> {
        match self {
            Self::Revision { blob, parent, .. } => {
                check(blob)?;
                parent.iter().try_for_each(check)
            }
            Self::RevisionEdit { revision, .. }
            | Self::RevisionAccept { revision, .. }
            | Self::RevisionReject { revision }
            | Self::RevisionRedact { revision } => check(revision),
        }
    }

    fn produces_identifier(&self) -> bool {
        matches!(self, Self::Revision { .. })
    }
}

/// Error applying an operation onto a state.
#[non_exhaustive]
#[derive(Error, Debug)]
pub enum ApplyError {
    #[error(transparent)]
    ObjectFormat(#[from] op::ObjectFormatMismatch),
    /// Causal dependency missing.
    ///
    /// This error indicates that the operations are not being applied
    /// in causal order, which is a requirement for this CRDT.
    ///
    /// For example, this can occur if an operation references another operation
    /// that hasn't happened yet.
    #[error("causal dependency {0:?} missing")]
    Missing(EntryId),
    /// General error initializing an identity.
    #[error("initialization failed: {0}")]
    Init(&'static str),
    /// Invalid signature over document blob.
    #[error("invalid signature from {0} for blob {1}")]
    InvalidSignature(PublicKey, Oid),
    /// The identity document embedded in an operation that carries a [`Revision`]
    /// action differs from the blob signed by the delegates.
    #[error("identity document blob {embedded} does not match signed blob {signed}")]
    DocMismatch { signed: Oid, embedded: Oid },
    /// Unauthorized action.
    #[error("not authorized to perform this action")]
    NotAuthorized,
    #[error("parent id is missing from revision")]
    MissingParent,
    #[error("verdict for this revision has already been applied")]
    DuplicateVerdict,
    #[error("revision is in an unexpected state")]
    UnexpectedState,
    #[error("delegate already accepted a sibling revision '{revision}'")]
    SiblingAccepted { revision: RevisionId },
    #[error("document does not contain any changes to current identity")]
    DocUnchanged,
    #[error("git: {0}")]
    Git(#[from] git::raw::Error),
    #[error("identity document error: {0}")]
    Doc(#[from] DocError),
    #[error("{author} is not a delegate, and only delegates are allowed to {action}")]
    NonDelegateUnauthorized { author: Did, action: String },
}

impl ApplyError {
    fn non_delegate_unauthorized(author: Did, action: &Action) -> Self {
        let action = match action {
            Action::Revision { .. } => "create a revision",
            Action::RevisionEdit { .. } => "edit a revision",
            Action::RevisionAccept { .. } => "accept a revision",
            Action::RevisionReject { .. } => "reject a revision",
            Action::RevisionRedact { .. } => "redact a revision",
        };
        Self::NonDelegateUnauthorized {
            author,
            action: action.to_string(),
        }
    }
}

/// Error updating or creating proposals.
#[derive(Error, Debug)]
pub enum Error {
    #[error("apply failed: {0}")]
    Apply(#[from] ApplyError),
    #[error("store: {0}")]
    Store(#[from] store::Error),
    #[error("op decoding failed: {0}")]
    Op(#[from] op::OpEncodingError),
    #[error(transparent)]
    Doc(#[from] DocError),
    #[error("revision {0} was not found")]
    NotFound(RevisionId),
}

/// Errors encountered while discovering delegates in an advertised history.
#[derive(Error, Debug)]
pub enum DiscoveryError {
    #[error(transparent)]
    Doc(#[from] DocError),
    #[error(transparent)]
    Operation(#[from] op::LoadError),
    #[error("invalid identity revision '{0}' in advertised history")]
    InvalidRevision(RevisionId),
    #[error("identity history exceeds the discovery limit of {0} delegates")]
    DelegateLimit(usize),
    #[error("identity history exceeds the discovery limit of {0} namespaces")]
    NamespaceLimit(usize),
    #[error("identity history exceeds the discovery limit of {0} operations")]
    OperationLimit(usize),
}

/// An evolving identity document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// The current revision of the document.
    /// Equal to the head of the identity branch.
    pub current: RevisionId,
    /// The initial revision of the document.
    pub root: RevisionId,

    /// Revisions.
    revisions: HashMap<RevisionId, Revision>,
    /// Timeline of events.
    timeline: Vec<EntryId>,
}

impl cob::store::CobWithType for Identity {
    fn type_name() -> &'static TypeName {
        &TYPENAME
    }
}

impl std::ops::Deref for Identity {
    type Target = Revision;

    fn deref(&self) -> &Self::Target {
        self.current()
    }
}

impl Identity {
    fn new(root: Revision) -> Self {
        let root_id = root.id;
        let founder = *root.author.id();

        debug_assert_eq!(
            *root.doc.delegates(),
            crate::identity::doc::Delegates::from(founder)
        );

        Self {
            root: root_id,
            current: root_id,
            revisions: HashMap::from_iter([(root_id, root)]),
            timeline: vec![root_id],
        }
    }

    pub fn initialize<'a, 'b, Repo, Signer>(
        doc: &Doc,
        store: &'a Repo,
        signer: &'b Signer,
    ) -> Result<IdentityMut<'a, 'b, Repo, Signer>, cob::store::Error>
    where
        Repo: WriteRepository + cob::Store<Namespace = NodeId>,
        Signer: crypto::Signer,
    {
        let mut store = cob::store::Store::open(store, WriteAs::new(signer))?;

        #[allow(clippy::unwrap_used)]
        let title = cob::Title::new("Initial revision").unwrap();

        #[allow(deprecated)]
        let (actions, embeds) = {
            let repo = store.repo();
            let signer = store.signer();
            Transaction::new_revision(title, "", doc, None, repo, signer)?.into_inner()
        };

        let actions = NonEmpty::from_vec(actions)
            .expect("Transaction::initial: transaction must contain at least one action");

        let (id, identity) = store.create("Initialize identity", actions, embeds)?;

        Ok(IdentityMut {
            id,
            identity,
            store,
        })
    }

    pub fn get<Repo>(object: &ObjectId, repo: &Repo) -> Result<Identity, store::Error>
    where
        Repo: ReadRepository + cob::Store,
    {
        use cob::store::CobWithType;

        cob::get::<Self, _>(repo, Self::type_name(), object)
            .map(|r| r.map(|cob| cob.object))?
            .ok_or_else(move || store::Error::NotFound(TYPENAME.clone(), *object))
    }

    /// Get a proposal mutably.
    pub fn get_mut<'a, 'b, Repo, Signer>(
        id: &ObjectId,
        repo: &'a Repo,
        signer: &'b Signer,
    ) -> Result<IdentityMut<'a, 'b, Repo, Signer>, store::Error>
    where
        Repo: WriteRepository + cob::Store<Namespace = NodeId>,
        Signer: crypto::Signer,
    {
        let obj = Self::get(id, repo)?;
        let store = cob::store::Store::open(repo, WriteAs::new(signer))?;

        Ok(IdentityMut {
            id: *id,
            identity: obj,
            store,
        })
    }

    /// Discover namespaces to fetch for the advertised identity.
    ///
    /// Revision parents identify delegates who may hold deciding votes.
    /// COB parents also include votes on rejected branches whose authors
    /// may never have been delegates on the accepted branch.
    ///
    /// The walk stops at an accepted local revision and skips operations
    /// already applied locally. It is bounded by [`DISCOVER_OPERATION_LIMIT`]
    /// operations and [`DISCOVER_NAMESPACE_LIMIT`] distinct namespaces.
    pub fn discover_namespaces<R: ReadRepository + cob::Store>(
        repo: &R,
        head: RevisionId,
        local: Option<RevisionId>,
    ) -> Result<BTreeSet<PublicKey>, DiscoveryError> {
        // Older clones may have the advertised revision but lack its votes.
        // Only stop at an accepted revision. Its deciding votes can be
        // descendants of that revision and need not be fetched again.
        let (stop, applied) = if let Some(id) = local
            && let Ok(identity) = repo.identity()
            && identity.revision(&id).is_some_and(Revision::is_accepted)
        {
            if id == head {
                return Ok(BTreeSet::new());
            }
            (Some(id), identity.timeline.iter().copied().collect())
        } else {
            (None, BTreeSet::new())
        };

        let mut delegates = BTreeSet::new();
        let mut authors = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut pending = Vec::new();
        let mut revision = Some(head);
        // Prioritize revision parents so a shared ancestor is validated
        // as a revision before any other COB edge can reach it.
        while let Some(id) = revision.or_else(|| pending.pop()) {
            if revision.is_none() && applied.contains(&id) {
                continue;
            }
            if Some(id) != stop && !seen.insert(id) {
                if revision.is_some() {
                    return Err(DiscoveryError::InvalidRevision(id));
                }
                continue;
            }
            if seen.len() > DISCOVER_OPERATION_LIMIT {
                return Err(DiscoveryError::OperationLimit(DISCOVER_OPERATION_LIMIT));
            }

            // Only revision parents require document and action validation.
            // Skip unreadable and unrelated COB parents as the loader does.
            if revision.is_none() {
                if let Ok(entry) = repo.load(id)
                    && entry.type_name() == &*TYPENAME
                {
                    authors.insert(*entry.author());
                    pending.extend(entry.parents);
                }
                continue;
            }

            let doc = Doc::load_at(id, repo)?;
            delegates.extend(doc.delegates().iter().copied().map(PublicKey::from));
            if delegates.len() > DISCOVER_NAMESPACE_LIMIT {
                return Err(DiscoveryError::DelegateLimit(DISCOVER_NAMESPACE_LIMIT));
            }

            if Some(id) == stop {
                revision = None;
                continue;
            }

            let op = Op::load(repo, id)?;
            let parent = op
                .actions
                .iter()
                .find_map(|action| {
                    let Action::Revision { blob, parent, .. } = action else {
                        return None;
                    };
                    (*blob == doc.blob).then_some(*parent)
                })
                .ok_or(DiscoveryError::InvalidRevision(id))?;

            if op.manifest.type_name != *TYPENAME
                || (parent.is_none() && (doc.blob != *repo.id() || doc.delegates().len() != 1))
            {
                return Err(DiscoveryError::InvalidRevision(id));
            }
            authors.insert(op.author);
            pending.extend(op.parents.into_iter().filter(|id| Some(*id) != parent));
            revision = parent;
        }

        delegates.extend(authors);
        if delegates.len() > DISCOVER_NAMESPACE_LIMIT {
            return Err(DiscoveryError::NamespaceLimit(DISCOVER_NAMESPACE_LIMIT));
        }
        Ok(delegates)
    }

    pub fn load<R: ReadRepository + cob::Store>(repo: &R) -> Result<Identity, RepositoryError> {
        let oid = repo.identity_root()?;
        let oid = ObjectId::from(oid);

        Self::get(&oid, repo).map_err(RepositoryError::from)
    }

    pub fn load_mut<'a, 'b, Repo, Signer>(
        repo: &'a Repo,
        signer: &'b Signer,
    ) -> Result<IdentityMut<'a, 'b, Repo, Signer>, RepositoryError>
    where
        Repo: WriteRepository + cob::Store<Namespace = NodeId>,
        Signer: crypto::Signer,
    {
        let oid = repo.identity_root()?;
        let oid = ObjectId::from(oid);

        Self::get_mut(&oid, repo, signer).map_err(RepositoryError::from)
    }
}

impl Identity {
    /// The repository identifier.
    #[deprecated]
    #[must_use]
    pub fn id(&self) -> RepoId {
        self.root().blob.into()
    }

    /// The current document.
    #[must_use]
    pub fn doc(&self) -> &Doc {
        &self.current().doc
    }

    /// The current revision.
    #[must_use]
    pub fn current(&self) -> &Revision {
        self.revision(&self.current)
            .expect("Identity::current: the current revision must always exist")
    }

    /// The initial revision of this identity.
    #[must_use]
    pub fn root(&self) -> &Revision {
        self.revision(&self.root)
            .expect("Identity::root: the root revision must always exist")
    }

    /// The head of the identity branch. This points to a commit that
    /// contains the current document blob.
    #[must_use]
    pub fn head(&self) -> Oid {
        self.current
    }

    /// A specific [`Revision`], that may be redacted.
    #[must_use]
    pub fn revision(&self, revision: &RevisionId) -> Option<&Revision> {
        let result = self.revisions.get(revision);
        debug_assert!(result.is_none_or(|result| &result.id == revision));
        result
    }

    /// The nearest accepted [`Revision`] among `revision` and its ancestors.
    #[must_use]
    pub(crate) fn nearest_accepted(&self, revision: &RevisionId) -> Option<&Revision> {
        let mut revision = self.revision(revision)?;
        while !revision.is_accepted() {
            revision = self.revision(&revision.parent?)?;
        }
        Some(revision)
    }

    /// All the [`Revision`]s that have not been redacted.
    pub fn revisions(&self) -> impl DoubleEndedIterator<Item = &Revision> {
        self.timeline.iter().filter_map(|id| {
            self.revisions
                .get(id)
                .filter(|revision| !matches!(revision.state, State::Redacted(_)))
        })
    }

    #[must_use]
    pub fn latest_by(&self, who: &Did) -> Option<&Revision> {
        self.revisions().rev().find(|r| r.author.id() == who)
    }

    #[inline]
    fn children_of(&self, id: &RevisionId) -> impl Iterator<Item = &RevisionId> {
        self.revision(id)
            .map(|revision| &revision.children)
            .into_iter()
            .flatten()
    }

    #[inline]
    fn siblings_of(&self, id: &RevisionId) -> impl Iterator<Item = &RevisionId> {
        self.revision(id)
            .and_then(|revision| revision.parent.as_ref())
            .map(|parent_id| {
                self.children_of(parent_id)
                    .filter(move |child| *child != id)
            })
            .into_iter()
            .flatten()
    }

    /// Checks if the `delegate` has already accepted any child of the provided
    /// `parent` that is active.
    ///
    /// The [`RevisionId`] is returned if one was found.
    ///
    /// Used to enforce the invariant that no two sibling, active [`Revision`]s
    /// should have an accepted vote from the same delegate.
    pub(crate) fn has_accepted_active_sibling(
        &self,
        parent: &RevisionId,
        delegate: &Did,
    ) -> Option<RevisionId> {
        self.children_of(parent).find_map(|child_id| {
            self.revision(child_id)
                .filter(|child| child.is_active())
                .and_then(|child| {
                    child
                        .accepted()
                        .any(|did| did == *delegate)
                        .then_some(*child_id)
                })
        })
    }
}

impl store::Cob for Identity {
    type Context = ();
    type Action = Action;
    type Error = ApplyError;

    fn from_root_in<R: ReadRepository>(
        op: Op,
        repo: &R,
        _context: &mut Self::Context,
    ) -> Result<Self, Self::Error> {
        op.validate_object_format(repo.object_format())?;
        let mut actions = op.actions.into_iter();
        let Some(Action::Revision {
            title,
            description,
            blob,
            signature,
            parent,
        }) = actions.next()
        else {
            return Err(ApplyError::Init(
                "the first action must be of type `revision`",
            ));
        };
        if parent.is_some() {
            return Err(ApplyError::Init(
                "the initial revision must not have a parent",
            ));
        }
        if actions.next().is_some() {
            return Err(ApplyError::Init(
                "the first operation must contain only one action",
            ));
        }
        let root = Doc::load_at(op.id, repo)?;
        if root.blob != blob {
            return Err(ApplyError::Init("invalid object id specified in revision"));
        }
        if root.blob != *repo.id() {
            return Err(ApplyError::Init(
                "repository root does not match identifier",
            ));
        }
        assert_eq!(root.commit, op.id);

        let founder = root.delegates().first();
        if founder.as_key() != &op.author {
            return Err(ApplyError::Init("delegate does not match committer"));
        }
        // Verify signature against root document. Since there is no previous document,
        // we verify it against itself.
        if root
            .verify_signature(founder, &signature, root.blob)
            .is_err()
        {
            return Err(ApplyError::InvalidSignature(**founder, root.blob));
        }
        let revision = Revision::new(
            root.commit,
            title,
            description,
            op.author.into(),
            root.blob,
            root.doc,
            State::Accepted,
            signature,
            parent,
            op.timestamp,
        );
        Ok(Identity::new(revision))
    }

    fn op_in<'a, R: ReadRepository, I: IntoIterator<Item = &'a cob::Entry>>(
        &mut self,
        op: Op,
        concurrent: I,
        repo: &R,
        _context: &mut Self::Context,
    ) -> Result<(), ApplyError> {
        op.validate_object_format(repo.object_format())?;
        let id = op.id;
        let mut concurrent = concurrent.into_iter().peekable();

        for action in op.actions {
            match self.action(action, id, op.author, op.timestamp, repo) {
                Ok(()) => {}
                // This particular error is returned when there is a mismatch between the expected
                // and the actual state of a revision, which can happen concurrently. Therefore
                // if there are other concurrent ops, it is not fatal and we simply ignore it.
                Err(ApplyError::UnexpectedState) if concurrent.peek().is_some() => {}
                // It is not a user error if the revision happens to be redacted by
                // the time this action is processed.
                Err(other) => return Err(other),
            }
            debug_assert!(!self.timeline.contains(&id));
            self.timeline.push(id);
        }
        Ok(())
    }
}

impl Identity {
    /// Apply a single action to the identity document.
    ///
    /// This function ensures a few things:
    /// * Only delegates can interact with the state.
    /// * There is only ever one accepted revision; this is the "current" revision.
    /// * There can be zero or more active revisions, up to the number of delegates.
    /// * An active revision is one that can be "voted" on.
    /// * Only an active revision can be accepted, rejected or edited.
    fn action<R: ReadRepository>(
        &mut self,
        action: Action,
        id: EntryId,
        author: ActorId,
        timestamp: Timestamp,
        repo: &R,
    ) -> Result<(), ApplyError> {
        let address = cob::Address::new(repo.id(), &TYPENAME, self.root);
        let did = author.into();

        match action {
            Action::RevisionAccept { revision: id, .. }
            | Action::RevisionReject { revision: id } => {
                let noun = match action {
                    Action::RevisionAccept { .. } => "acceptance",
                    Action::RevisionReject { .. } => "rejection",
                    Action::Revision { .. }
                    | Action::RevisionEdit { .. }
                    | Action::RevisionRedact { .. } => unreachable!(),
                };

                let revision = self.revision(&id).ok_or(ApplyError::Missing(id))?;

                match revision.state {
                    state @ (State::Accepted | State::Rejected(_) | State::Redacted(_)) => {
                        log::debug!(
                            "{address}: Skipping {noun} of revision {id} by {did} because it already is {}.",
                            state.display_with_reason()
                        );
                    }
                    State::Active => {
                        let parent_id = revision.parent.ok_or(ApplyError::MissingParent)?;
                        let parent = self
                            .revision(&parent_id)
                            .ok_or(ApplyError::Missing(parent_id))?;

                        if !parent.is_delegate(&did) {
                            return Err(ApplyError::non_delegate_unauthorized(did, &action));
                        }

                        log::trace!("{address}: Applying {noun} of active revision {id} by {did}.");

                        match action {
                            Action::RevisionAccept { signature, .. } => {
                                // A delegate may only accept one Active child
                                // of a given parent. If they already accepted a
                                // sibling, silently skip this vote.
                                // This handles old histories where the
                                // invariant was not enforced.
                                if let Some(revision_id) =
                                    self.has_accepted_active_sibling(&parent_id, &did)
                                {
                                    log::debug!(
                                        "{address}: Skipping accept of {id} by {did}: \
                                         already accepted an active revision '{revision_id}'.",
                                    );
                                    return Ok(());
                                }

                                parent
                                    .verify_signature(&author, &signature, revision.blob)
                                    .map_err(|_source| {
                                        ApplyError::InvalidSignature(author, revision.blob)
                                    })?;

                                self.revision_mut(&id)?
                                    .vote(author, Verdict::Accept(signature))?;
                                self.adopt(address, id);
                            }
                            Action::RevisionReject { .. } => {
                                let rejection_threshold =
                                    parent.delegates().len() - parent.majority();

                                let revision = self.revision_mut(&id)?;
                                revision.vote(author, Verdict::Reject)?;

                                if revision.rejected().count() > rejection_threshold {
                                    revision.state = State::Rejected(RejectedBy::Vote);
                                    self.cascade(address, id, State::Rejected(RejectedBy::Parent))
                                }
                            }
                            Action::Revision { .. }
                            | Action::RevisionEdit { .. }
                            | Action::RevisionRedact { .. } => unreachable!(),
                        }
                    }
                }
            }
            Action::RevisionEdit {
                title,
                description,
                revision: id,
            } => {
                let revision = self.revision_mut(&id)?;
                if !revision.is_active() {
                    log::debug!("{address}: Cannot edit revision {id} because it is not active.",);
                    return Err(ApplyError::UnexpectedState);
                }
                if revision.author.public_key() != &author {
                    log::debug!(
                        "{address}: {} cannot edit revision created by {}.",
                        author,
                        revision.author.public_key()
                    );
                    // Since the author never changes, we can safely mark this as invalid.
                    return Err(ApplyError::NotAuthorized);
                }

                revision.title = title;
                revision.description = description;
            }
            Action::RevisionRedact { revision: id } => {
                let revision = self.revision_mut(&id)?;

                if revision.author.public_key() != &author {
                    log::debug!(
                        "{address}: {author} cannot redact revision created by {}.",
                        revision.author.public_key()
                    );
                    // Since the author never changes, we can safely mark this as invalid.
                    return Err(ApplyError::NotAuthorized);
                }

                if !revision.is_active() {
                    log::debug!("{address}: Cannot redact inactive revision {id}.");
                    return Ok(());
                }

                log::debug!("{address}: Redacting revision {id}.");
                revision.state = State::Redacted(RedactedBy::Author);

                self.cascade(address, id, State::Redacted(RedactedBy::Parent));
            }
            Action::Revision {
                title,
                description,
                blob,
                signature,
                parent: parent_id,
            } => {
                debug_assert_eq!(self.revisions.get(&id), None, "revision visited twice");

                let embedded = Doc::blob_at(id, repo)?;
                if Oid::from(embedded.id()) != blob {
                    return Err(ApplyError::DocMismatch {
                        signed: blob,
                        embedded: embedded.id().into(),
                    });
                }
                let doc = Doc::from_blob(&embedded)?;

                // All revisions but the first one must have a parent.
                let parent_id = parent_id.ok_or(ApplyError::MissingParent)?;
                let parent = self.revision(&parent_id).ok_or(ApplyError::MissingParent)?;

                if !parent.is_delegate(&did) {
                    return Err(ApplyError::NonDelegateUnauthorized {
                        author: author.into(),
                        action: "create a revision".to_string(),
                    });
                }

                // We expect the revision to make a change compared to its parent.
                if doc == parent.doc {
                    return Err(ApplyError::DocUnchanged);
                }

                // Verify signature over new blob, using trusted delegates.
                if parent.verify_signature(&author, &signature, blob).is_err() {
                    return Err(ApplyError::InvalidSignature(author, blob));
                }

                // If the parent is already rejected or redacted, this revision is dead on arrival.
                // Furthermore, if the parent is accepted but is NO LONGER the current revision,
                // it means a sibling was already adopted and this is a late-arriving fork.
                let state = match parent.state {
                    state @ (State::Rejected(RejectedBy::Parent)
                    | State::Redacted(RedactedBy::Parent)) => state,
                    State::Rejected(RejectedBy::Vote | RejectedBy::Sibling(_)) => {
                        State::Rejected(RejectedBy::Parent)
                    }
                    State::Redacted(RedactedBy::Author) => State::Redacted(RedactedBy::Parent),
                    State::Accepted => {
                        match parent
                            .children
                            .iter()
                            .find(|id| {
                                self.revisions
                                    .get(id)
                                    .is_some_and(|r| r.state == State::Accepted)
                            })
                            .copied()
                        {
                            Some(sibling) => {
                                log::debug!(
                                    "{address}: Revision {id} is rejected because sibling {sibling} was already accepted.",
                                );
                                State::Rejected(RejectedBy::Sibling(sibling))
                            }
                            None => State::Active,
                        }
                    }
                    State::Active => State::Active,
                };

                // Check BEFORE inserting the new revision, so it doesn't count
                // as its own sibling. If the author already has an accept on an
                // Active sibling, their implicit author accept will be stripped
                // after creation.
                let should_strip_author_accept = matches!(state, State::Active)
                    .then(|| self.has_accepted_active_sibling(&parent_id, &did))
                    .flatten();

                let revision = Revision::new(
                    id,
                    title,
                    description,
                    author.into(),
                    blob,
                    doc,
                    state,
                    signature,
                    Some(parent_id),
                    timestamp,
                );

                self.revisions.insert(id, revision);
                self.revision_mut(&parent_id)?.children.push(id);

                if let Some(revision_id) = should_strip_author_accept {
                    log::debug!(
                        "{address}: Stripping implicit accept from revision {id} by {did}: \
                         already accepted the active revision {revision_id}.",
                    );
                    self.revision_mut(&id)?.verdicts.remove(&author);
                }

                if state == State::Active {
                    self.adopt(address, id);
                }
            }
        }
        Ok(())
    }

    /// Try to adopt an active revision as the current one.
    ///
    /// # Panics
    ///
    /// If the revision with the given ID is not active or lookup from
    /// `self.revisions` returns a revision with a different ID.
    ///
    /// If the parent revision of the revision with given ID does not exist.
    fn adopt(&mut self, address: cob::Address<'_>, id: RevisionId) {
        let mut next = Some(id);
        while let Some(id) = next {
            next = self.adopt_one(address, id);
        }
    }

    /// Adopt one revision and return the first eligible queued child.
    /// Adopting that child rejects all its siblings.
    fn adopt_one(&mut self, address: cob::Address<'_>, id: RevisionId) -> Option<RevisionId> {
        if self.current == id {
            return None;
        }

        let candidate = self.revision(&id).expect("revision exists");

        assert_eq!(candidate.state, State::Active);

        let parent = candidate.parent.expect("revision has parent");
        if parent != self.current {
            log::debug!(
                "{address}: Cannot adopt revision {} because its parent {} is not the current revision {}.",
                id,
                parent,
                self.current
            );
            return None;
        }

        let votes = candidate.accepted().count();
        if !self.is_majority(votes) {
            log::trace!(
                "{address}: Revision {} has {} votes, but needs {} to be adopted.",
                id,
                votes,
                self.majority()
            );
            return None;
        }

        for sibling in self.siblings_of(&id).copied().collect::<Vec<_>>() {
            let Some(revision) = self.revisions.get_mut(&sibling) else {
                continue;
            };

            if revision.state != State::Active {
                continue;
            }

            log::debug!(
                "{address}: Adoption of {} causes {} (a sibling) to be rejected.",
                id,
                sibling
            );

            revision.state = State::Rejected(RejectedBy::Sibling(id));

            self.cascade(address, sibling, State::Rejected(RejectedBy::Parent));
        }

        self.current = id;
        self.revision_mut(&id)
            .expect("current revision exists")
            .state = State::Accepted;

        // Re-evaluate active children under the new quorum rules.
        // Because `self.current` just changed, the delegate list
        // might have changed, thus `self.majority()` might have changed.
        self.children_of(&id)
            .find(|child| {
                self.revisions.get(child).is_some_and(|r| {
                    r.state == State::Active
                        && self
                            .is_majority(r.accepted().filter(|did| self.is_delegate(did)).count())
                })
            })
            .copied()
    }

    /// Apply state to all active children of the given revision, recursively.
    fn cascade(&mut self, address: cob::Address<'_>, parent: RevisionId, state: State) {
        debug_assert!(matches!(
            state,
            State::Rejected(RejectedBy::Parent) | State::Redacted(RedactedBy::Parent)
        ));

        let mut descendants = self.children_of(&parent).copied().collect::<Vec<_>>();

        while let Some(next) = descendants.pop() {
            let Some(revision) = self.revisions.get_mut(&next) else {
                continue;
            };

            if revision.state != State::Active {
                continue;
            }

            log::trace!(
                "{address}: Cascading state from {} causes {} to be {}.",
                parent,
                next,
                state,
            );
            revision.state = state;
            descendants.extend(self.children_of(&next));
        }
    }

    /// A specific [`Revision`], mutably.
    ///
    /// # Errors
    ///
    /// Returns `ApplyError::Missing` if the revision is not found.
    fn revision_mut(&mut self, id: &RevisionId) -> Result<&mut Revision, ApplyError> {
        let revision = self.revisions.get_mut(id).ok_or(ApplyError::Missing(*id));

        #[cfg(debug_assertions)]
        if let Some(actual_id) = revision.as_ref().ok().map(|r| r.id) {
            debug_assert_eq!(actual_id, *id)
        }

        revision
    }
}

impl<R: ReadRepository> cob::Evaluate<R> for Identity {
    type Context = <Self as Cob>::Context;
    type Error = Error;

    fn init_in(
        entry: &cob::Entry,
        repo: &R,
        context: &mut Self::Context,
    ) -> Result<Self, Self::Error> {
        Identity::from_root_in(Op::try_from(entry)?, repo, context).map_err(Error::Apply)
    }

    fn apply_in<'a, I: Iterator<Item = (&'a EntryId, &'a cob::Entry)>>(
        &mut self,
        entry: &cob::Entry,
        concurrent: I,
        repo: &R,
        context: &mut Self::Context,
    ) -> Result<(), Self::Error> {
        let op = Op::try_from(entry)?;

        self.op_in(op, concurrent.map(|(_, e)| e), repo, context)
            .map_err(Error::Apply)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Verdict {
    /// An accepting verdict must supply the [`Signature`] over the
    /// new proposed [`Doc`].
    Accept(#[serde(with = "signature")] Signature),
    /// Rejecting the proposed [`Doc`].
    Reject,
}

/// State of a revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// The initial state of any revision.
    ///
    /// If a revision receives a majority of accepting votes, it is adopted and
    /// transitions to [`Self::Accepted`]. Also, all its sibling revisions
    /// transition to [`Self::Rejected`].
    ///
    /// If a revision receives a majority of rejecting votes,
    /// it transitions to [`Self::Rejected`]. This has no impact on sibling
    /// revisions.
    ///
    /// If a revision is redacted (this can only be done by its authoring
    /// delegate), it transitions to [`Self::Redacted`]. From there, no further
    /// state transitions are possible. This can be viewed as a form of
    /// withdrawal of the revision.
    Active,
    /// The revision was accepted by a majority of delegates.
    /// Accepted revisions cannot be redacted or rejected.
    Accepted,
    /// The revision was rejected by a majority of delegates, or
    /// a sibling revision was accepted by a majority of delegates or
    /// an ancestor was rejected.
    Rejected(RejectedBy),
    /// The author decided to redact/withdraw the revision, or
    /// an ancestor was redacted.
    Redacted(RedactedBy),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RejectedBy {
    /// Rejected due to majority of delegates rejecting this revision.
    Vote,
    /// Rejected due to the parent revision being rejected.
    Parent,
    /// Rejected due to a sibling revision being accepted.
    Sibling(RevisionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RedactedBy {
    /// Redacted by the author.
    Author,
    /// Redacted due to the parent revision being redacted.
    Parent,
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Active => write!(f, "active"),
            Self::Accepted => write!(f, "accepted"),
            Self::Rejected(_) => write!(f, "rejected"),
            Self::Redacted(_) => write!(f, "redacted"),
        }
    }
}

impl std::fmt::Display for RejectedBy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RejectedBy::Vote => write!(f, "vote"),
            RejectedBy::Parent => write!(f, "parent"),
            RejectedBy::Sibling(oid) => write!(f, "sibling '{oid}'"),
        }
    }
}

impl std::fmt::Display for RedactedBy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RedactedBy::Author => write!(f, "author"),
            RedactedBy::Parent => write!(f, "parent"),
        }
    }
}

impl State {
    /// The implementation of [`std::fmt::Display`] for [`State`] only displays
    /// the state itself, but in some contexts it is useful to also display the
    /// reason for rejection or redaction, if applicable.
    /// This function returns a [`std::fmt::Display`] implementation that
    /// includes the reason for [`Self::Rejected`] or [`Self::Redacted`].
    #[must_use]
    pub fn display_with_reason(&self) -> impl std::fmt::Display {
        const BY: &str = "by";
        match self {
            Self::Active | Self::Accepted => self.to_string(),
            Self::Rejected(by) => format!("{self} {BY} {by}"),
            Self::Redacted(by) => format!("{self} {BY} {by}"),
        }
    }
}

/// A new [`Doc`] for an [`Identity`]. The revision can be
/// reviewed by gathering [`Signature`]s for accepting the changes, or
/// rejecting them.
///
/// Once a revision has reached the quorum threshold of the previous
/// [`Identity`] it is then adopted as the current identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Revision {
    /// The id of this revision. Points to a commit.
    pub id: RevisionId,
    /// Identity document blob at this revision.
    pub blob: Oid,
    /// Title of the proposal.
    pub title: cob::Title,
    /// State of the revision.
    pub state: State,
    /// Description of the proposal.
    pub description: String,
    /// Author of this proposed revision.
    pub author: Author,
    /// New [`Doc`] that will replace `previous`' document.
    pub doc: Doc,
    /// Physical timestamp of this proposal revision.
    pub timestamp: Timestamp,
    /// Parent revision.
    pub parent: Option<RevisionId>,

    /// Signatures and rejections given by the delegates.
    verdicts: HashMap<PublicKey, Verdict>,

    /// Children of this revision.
    children: Vec<RevisionId>,
}

impl std::ops::Deref for Revision {
    type Target = Doc;

    fn deref(&self) -> &Self::Target {
        &self.doc
    }
}

impl Revision {
    pub fn signatures(&self) -> impl Iterator<Item = (&PublicKey, Signature)> {
        self.verdicts().filter_map(|(key, verdict)| match verdict {
            Verdict::Accept(sig) => Some((key, *sig)),
            Verdict::Reject => None,
        })
    }

    #[must_use]
    pub fn is_accepted(&self) -> bool {
        matches!(self.state, State::Accepted)
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(self.state, State::Active)
    }

    pub fn verdicts(&self) -> impl Iterator<Item = (&PublicKey, &Verdict)> {
        self.verdicts.iter()
    }

    pub fn accepted(&self) -> impl Iterator<Item = Did> + '_ {
        self.signatures().map(|(key, _)| key.into())
    }

    pub fn rejected(&self) -> impl Iterator<Item = Did> + '_ {
        self.verdicts().filter_map(|(key, v)| match v {
            Verdict::Accept(_) => None,
            Verdict::Reject => Some(key.into()),
        })
    }

    pub fn sign(
        &self,
        signer: &impl crypto::Signer,
        format: ObjectFormat,
    ) -> Result<Signature, DocError> {
        self.doc.signature_of(signer, format)
    }
}

// Private functions that may not do all the verification. Use with caution.
impl Revision {
    fn vote(&mut self, author: ActorId, verdict: Verdict) -> Result<(), ApplyError> {
        let std::collections::hash_map::Entry::Vacant(slot) = self.verdicts.entry(author) else {
            return Err(ApplyError::DuplicateVerdict);
        };
        slot.insert(verdict);
        Ok(())
    }

    fn new(
        id: RevisionId,
        title: cob::Title,
        description: String,
        author: Author,
        blob: Oid,
        doc: Doc,
        state: State,
        signature: Signature,
        parent: Option<RevisionId>,
        timestamp: Timestamp,
    ) -> Self {
        let verdicts = HashMap::from_iter([(*author.public_key(), Verdict::Accept(signature))]);

        Self {
            id,
            title,
            description,
            author,
            blob,
            doc,
            state,
            verdicts,
            parent,
            children: Vec::new(),
            timestamp,
        }
    }
}

impl<R: ReadRepository> store::Transaction<Identity, R> {
    pub fn accept(
        &mut self,
        revision: RevisionId,
        signature: Signature,
    ) -> Result<(), store::Error> {
        self.push(Action::RevisionAccept {
            revision,
            signature,
        })
    }

    pub fn reject(&mut self, revision: RevisionId) -> Result<(), store::Error> {
        self.push(Action::RevisionReject { revision })
    }

    pub fn edit(
        &mut self,
        revision: RevisionId,
        title: cob::Title,
        description: impl ToString,
    ) -> Result<(), store::Error> {
        self.push(Action::RevisionEdit {
            revision,
            title,
            description: description.to_string(),
        })
    }

    pub fn redact(&mut self, revision: RevisionId) -> Result<(), store::Error> {
        self.push(Action::RevisionRedact { revision })
    }
}

impl<Repo: WriteRepository> store::Transaction<Identity, Repo> {
    pub fn new_revision(
        title: cob::Title,
        description: impl ToString,
        doc: &Doc,
        parent: Option<RevisionId>,
        repo: &Repo,
        signer: &impl crypto::Signer,
    ) -> Result<Self, store::Error> {
        let mut tx = Transaction::default();

        let (blob, bytes, signature) = doc
            .sign(signer, repo.object_format())
            .map_err(store::Error::Identity)?;
        // Store document blob in repository.
        let embed =
            Embed::<Uri>::store("radicle.json", &bytes, repo.raw()).map_err(store::Error::Git)?;

        debug_assert_eq!(embed.content, Uri::from(blob)); // Make sure we pre-computed the correct OID for the blob.

        // Identity document.
        tx.embed([embed])?;

        // Revision metadata.
        tx.push(Action::Revision {
            title,
            description: description.to_string(),
            blob,
            parent,
            signature,
        })?;

        Ok(tx)
    }
}

/// A writable identity COB.
///
/// Writes persist the COB but do not update the repository's `rad/id` ref.
/// Callers must synchronize that ref with the resulting [`Identity::current`],
/// which can differ from the revision being accepted if a queued child is adopted.
pub struct IdentityMut<'a, 'b, Repo, Signer: crypto::Signer> {
    pub id: ObjectId,

    identity: Identity,
    store: store::Store<'a, Identity, Repo, WriteAs<'b, Signer>>,
}

impl<Repo, Signer: crypto::Signer> fmt::Debug for IdentityMut<'_, '_, Repo, Signer> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdentityMut")
            .field("id", &self.id)
            .field("identity", &self.identity)
            .finish()
    }
}

impl<Repo, Signer: crypto::Signer> IdentityMut<'_, '_, Repo, Signer>
where
    Repo: WriteRepository + cob::Store<Namespace = NodeId>,
{
    /// Reload the identity data from storage.
    #[cfg(test)]
    pub fn reload(&mut self) -> Result<(), store::Error> {
        self.identity = self
            .store
            .get(&self.id)?
            .ok_or_else(|| store::Error::NotFound(TYPENAME.clone(), self.id))?;

        Ok(())
    }

    pub fn transaction<F>(&mut self, message: &str, operations: F) -> Result<EntryId, Error>
    where
        F: FnOnce(&mut Transaction<Identity, Repo>, &Repo) -> Result<(), store::Error>,
    {
        let mut tx = Transaction::default();
        operations(&mut tx, self.store.as_ref())?;

        self.commit(tx, message)
    }

    fn commit(&mut self, tx: Transaction<Identity, Repo>, message: &str) -> Result<EntryId, Error> {
        let (doc, commit) = tx.commit(message, self.id, &mut self.store)?;
        self.identity = doc;

        Ok(commit)
    }

    /// Update the identity by proposing a new revision.
    ///
    /// If the signer is the only delegate, the revision is adopted automatically.
    ///
    /// # Errors
    ///
    /// [`SiblingAccepted`]: If the delegate has already accepted an active
    /// revision that shares the same parent as the provided `revision`.
    ///
    /// [`SiblingAccepted`]: ApplyError::SiblingAccepted
    pub fn update(
        &mut self,
        title: cob::Title,
        description: impl ToString,
        doc: &Doc,
    ) -> Result<RevisionId, Error> {
        #[allow(deprecated)]
        let did: Did = self.store.signer().public_key().into();
        if let Some(revision_id) = self.has_accepted_active_sibling(&self.current, &did) {
            return Err(Error::Apply(ApplyError::SiblingAccepted {
                revision: revision_id,
            }));
        }

        let parent = Some(self.current);

        #[allow(deprecated)]
        let tx = {
            let signer = self.store.signer();
            let repo = self.store.repo();
            Transaction::new_revision(title, description, doc, parent, repo, signer)?
        };
        self.commit(tx, "Propose revision")
    }

    /// Accept an active revision.
    ///
    /// # Errors
    ///
    /// [`SiblingAccepted`]: If the delegate has already accepted an active
    /// revision that shares the same parent as the provided `revision`.
    ///
    /// [`SiblingAccepted`]: ApplyError::SiblingAccepted
    pub fn accept(&mut self, revision: &RevisionId) -> Result<EntryId, Error> {
        let id = *revision;
        let revision = self.revision(revision).ok_or(Error::NotFound(id))?;

        if let Some(parent_id) = revision.parent {
            #[allow(deprecated)]
            let did: Did = self.store.signer().public_key().into();
            if let Some(revision_id) = self.has_accepted_active_sibling(&parent_id, &did) {
                return Err(Error::Apply(ApplyError::SiblingAccepted {
                    revision: revision_id,
                }));
            }
        }

        #[allow(deprecated)]
        let signature = revision.sign(self.store.signer(), self.store.object_format())?;

        self.transaction("Accept revision", |tx, _| tx.accept(id, signature))
    }

    /// Reject an active revision.
    pub fn reject(&mut self, revision: RevisionId) -> Result<EntryId, Error> {
        self.transaction("Reject revision", |tx, _| tx.reject(revision))
    }

    /// Redact a revision.
    pub fn redact(&mut self, revision: RevisionId) -> Result<EntryId, Error> {
        self.transaction("Redact revision", |tx, _| tx.redact(revision))
    }

    /// Edit an active revision's title or description.
    pub fn edit(
        &mut self,
        revision: RevisionId,
        title: cob::Title,
        description: String,
    ) -> Result<EntryId, Error> {
        self.transaction("Edit revision", |tx, _| {
            tx.edit(revision, title, description)
        })
    }
}

impl<Repo, Signer: crypto::Signer> Deref for IdentityMut<'_, '_, Repo, Signer> {
    type Target = Identity;

    fn deref(&self) -> &Self::Target {
        &self.identity
    }
}

/// This module defines functions to serialize and deserialize [`Signature`]
/// to/from a Unicode string in [multibase format].
///
/// Serialization to `base58btc` uses  [`multibase::encode`] with
/// [`multibase::Base::Base58Btc`] and deserialization uses [`multibase::decode`].
///
/// The names of these functions are so that the module can be consumed via
/// `serde_derive`'s `with`, see <https://serde.rs/field-attrs.html#with>. This
/// is done in particular for variants of [`Action`] and [`Verdict`] that carry
/// a [`Signature`].
///
/// This module exists because, historically, [`Signature`] was a type that did
/// implement [`serde::Serialize`] and [`serde::Deserialize`], but it was
/// changed to refer to `ed25519::Signature` in order to maximize compatibility,
/// which does not implement these traits.
/// So, for backwards compatibility, this module fills the gap by providing a
/// way to (de)serialize [`Signature`].
///
/// [multibase format]: https://datatracker.ietf.org/doc/draft-multiformats-multibase/
mod signature {
    pub fn serialize<Serializer>(
        signature: &crypto::Signature,
        serializer: Serializer,
    ) -> Result<Serializer::Ok, Serializer::Error>
    where
        Serializer: serde::Serializer,
    {
        serializer.serialize_str(&multibase::encode(
            multibase::Base::Base58Btc,
            signature.to_bytes(),
        ))
    }

    pub fn deserialize<'de, Deserializer>(
        deserializer: Deserializer,
    ) -> Result<crypto::Signature, Deserializer::Error>
    where
        Deserializer: serde::Deserializer<'de>,
    {
        use serde::Deserialize;

        let (_, bytes) = multibase::decode(String::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)?;
        crypto::Signature::from_slice(bytes.as_slice()).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    mod property;

    use qcheck_macros::quickcheck;

    use crate::cob::{self, Title};
    use crate::crypto::{PublicKey, Signer as _, SigningKey};
    use crate::identity::Visibility;
    use crate::identity::did::Did;
    use crate::identity::doc::{GetPayload as _, PayloadId};
    use crate::rad;
    use crate::storage::ReadStorage as _;
    use crate::storage::git::Storage;
    use crate::test::setup::{Network, NodeWithRepo};
    use crate::test::{self, fixtures};

    use super::*;

    #[quickcheck]
    fn prop_json_eq_str(pk: PublicKey, proj: RepoId, did: Did) {
        let json = serde_json::to_string(&pk).unwrap();
        assert_eq!(format!("\"{pk}\""), json);

        let json = serde_json::to_string(&proj).unwrap();
        assert_eq!(format!("\"{}\"", proj.urn()), json);

        let json = serde_json::to_string(&did).unwrap();
        assert_eq!(format!("\"{did}\""), json);
    }

    #[cfg(feature = "unstable-sha256")]
    #[test]
    fn mixed_format_identity_revisions_are_rejected() {
        use crate::cob::test::SignerOpExt as _;

        let NodeWithRepo { mut node, repo } = NodeWithRepo::default();
        let format = repo.object_format();
        let foreign = Oid::ZERO_SHA256;
        assert_eq!(format, ObjectFormat::Sha1);
        let mut identity = Identity::load(&*repo).unwrap();
        let mut root = Op::load(&*repo, identity.root).unwrap();
        let Action::Revision { blob, .. } = &mut root.actions.head else {
            unreachable!()
        };
        *blob = foreign;
        assert!(matches!(
            Identity::from_root(root, &*repo),
            Err(ApplyError::ObjectFormat(_))
        ));

        let before = identity.clone();
        let update = node.signer.op::<Identity>(
            [
                Action::RevisionReject {
                    revision: identity.root,
                },
                Action::RevisionRedact { revision: foreign },
            ],
            format,
        );
        assert!(matches!(
            identity.op(update, [], &*repo),
            Err(ApplyError::ObjectFormat(_))
        ));
        assert_eq!(identity, before);
    }

    #[test]
    fn invalid_payload_can_be_repaired() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let valid = identity.doc().clone();
        let invalid = fixtures::propose_invalid_project_name(&mut identity, &node.signer, &valid);
        assert_eq!(identity.current, invalid);
        repo.set_identity_head_to(invalid).unwrap();

        let mut identity = Identity::load_mut(&*repo, &node.signer)
            .expect("an identity with an invalid payload must be editable");
        let repaired = identity
            .update(Title::new("Fix name").unwrap(), "", &valid)
            .unwrap();
        assert_eq!(identity.current, repaired);
        assert_eq!(repo.set_identity_head().unwrap(), repaired);
        assert_eq!(repo.identity_doc().unwrap().doc, valid);
    }

    #[test]
    fn identity_updates() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(103);
        let signer = &node.signer;
        let mut identity = Identity::load_mut(&*repo, signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        let title = Title::new("Identity update").unwrap();
        let description = "";
        let r0 = identity.current;

        // The initial state is accepted.
        assert!(identity.current().is_accepted());
        // Using an identical document to the current one fails.
        identity
            .update(title.clone(), description, &doc.clone().verified().unwrap())
            .unwrap_err();
        assert_eq!(identity.current, r0);

        // Change threshold to `2`, even though there's only one delegate. This should
        // fail as it makes the master branch immutable.
        doc.threshold = 2;
        assert!(doc.clone().verified().is_err());

        // Let's add another delegate.
        doc.delegate(bob.public_key().into());
        // The update should go through now.
        let r1 = identity
            .update(title.clone(), description, &doc.clone().verified().unwrap())
            .unwrap();
        assert!(identity.revision(&r1).unwrap().is_accepted());
        assert_eq!(identity.current, r1);
        // With two delegates now, we need two signatures for any update to go through.
        // So this next update shouldn't be accepted as canonical until the second delegate
        // signs it.
        doc.visibility = Visibility::private([]);
        let r2 = identity
            .update(title.clone(), description, &doc.clone().verified().unwrap())
            .unwrap();
        // R1 is still the head.
        assert_eq!(identity.current, r1);
        assert_eq!(identity.revision(&r2).unwrap().state, State::Active);
        assert_eq!(repo.canonical_identity_head().unwrap(), r1);
        assert_eq!(
            repo.identity_doc().unwrap().visibility(),
            &Visibility::Public
        );
        // Now let's add a signature on R2 from Bob.
        let mut bob_identity = Identity::load_mut(&*repo, &bob).unwrap();
        bob_identity.accept(&r2).unwrap();

        identity.reload().unwrap();

        // R2 is now the head.
        assert_eq!(identity.current, r2);
        assert_eq!(identity.revision(&r2).unwrap().state, State::Accepted);
        assert_eq!(repo.canonical_identity_head().unwrap(), r2);
        assert_eq!(
            repo.canonical_identity_doc().unwrap().visibility(),
            &Visibility::private([])
        );
    }

    #[test]
    fn discover_namespaces_in_pending_revision() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = *SigningKey::mock(103).public_key();
        let carol = *SigningKey::mock(104).public_key();
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.delegate(bob.into());
        let local = identity
            .update(Title::new("Add Bob").unwrap(), "", &doc.verified().unwrap())
            .unwrap();

        // Bob's vote is still needed to accept his replacement.
        let mut doc = identity.doc().clone().edit();
        doc.rescind(&bob.into()).unwrap();
        doc.delegate(carol.into());
        let head = identity
            .update(
                Title::new("Replace Bob with Carol").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        assert_eq!(identity.current, local);
        assert_eq!(
            Identity::discover_namespaces(&*repo, head, Some(local)).unwrap(),
            BTreeSet::from([*node.signer.public_key(), bob, carol])
        );
        assert!(
            Identity::discover_namespaces(&*repo, local, Some(local))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn identity_doc_at_checks_accepted_history() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(103);
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        let title = Title::new("Identity update").unwrap();
        let r0 = identity.current;

        doc.delegate(bob.public_key().into());
        let r1 = identity
            .update(title.clone(), "", &doc.clone().verified().unwrap())
            .unwrap();
        repo.set_identity_head_to(identity.current).unwrap();
        // With two delegates, this revision stays pending until Bob accepts.
        doc.visibility = Visibility::private([]);
        let r2 = identity
            .update(title, "", &doc.clone().verified().unwrap())
            .unwrap();
        let forged = cob::test::forge_identity(repo.raw(), &doc.verified().unwrap());

        assert_eq!(repo.identity_doc_at(r0).unwrap().commit, r0);
        assert_eq!(repo.identity_doc_at(r1).unwrap().commit, r1);
        for commit in [r2, forged] {
            assert_eq!(Doc::load_at(commit, &*repo).unwrap().commit, commit);
            assert!(matches!(
                repo.identity_doc_at(commit),
                Err(crate::storage::IdentityDocError::UnacceptedRevision(id)) if id == commit
            ));
        }

        // The current-document lookup also rejects an unaccepted cached head.
        repo.set_identity_head_to(r2).unwrap();
        assert!(matches!(
            repo.identity_doc(),
            Err(crate::storage::IdentityDocError::UnacceptedRevision(id)) if id == r2
        ));
        repo.set_identity_head_to(r1).unwrap();

        let mut identity = Identity::load_mut(&*repo, &bob).unwrap();
        identity.accept(&r2).unwrap();
        // Accepted revisions are recognized even ahead of cached `rad/id`.
        assert_eq!(repo.identity_head().unwrap(), r1);
        assert_eq!(repo.identity_doc_at(r2).unwrap().commit, r2);
        assert_eq!(repo.canonical_identity_doc().unwrap().commit, r2);
        repo.set_identity_head_to(identity.current).unwrap();

        for revision in [r0, r1, r2] {
            assert_eq!(
                repo.identity_doc_at(revision).unwrap(),
                Doc::load_at(revision, &*repo).unwrap()
            );
        }
    }

    #[test]
    fn evaluation_reuses_the_identity_cache() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(103);
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let root = identity.current;
        let mut doc = identity.doc().clone().edit();
        doc.delegate(bob.public_key().into());
        let title = Title::new("Identity update").unwrap();
        let accepted = identity
            .update(title.clone(), "", &doc.clone().verified().unwrap())
            .unwrap();
        repo.set_identity_head_to(accepted).unwrap();
        doc.visibility = Visibility::private([]);
        let proposal = identity
            .update(title, "", &doc.verified().unwrap())
            .unwrap();

        let mut context = storage::IdentityLookup::default();
        let nearest = |head, ctx: &mut _| repo.nearest_identity_doc_at(head, ctx).unwrap().commit;
        assert_eq!(nearest(proposal, &mut context), accepted);
        assert_eq!(nearest(root, &mut context), root);

        // A vote on a different handle changes the tips without moving rad/id.
        let other = node.storage.repository(repo.id).unwrap();
        Identity::load_mut(&other, &bob)
            .unwrap()
            .accept(&proposal)
            .unwrap();
        assert_eq!(nearest(proposal, &mut context), accepted);

        // An independent read refreshes the same cache used by the batch.
        assert_eq!(repo.identity_doc_at(proposal).unwrap().commit, proposal);
        assert_eq!(nearest(proposal, &mut context), proposal);

        // Both handles have cached the vote. Only this handle's cache has
        // been checked in this batch, even though the RID and root match.
        assert_eq!(other.identity_doc_at(proposal).unwrap().commit, proposal);
        cob::object::Storage::remove(&*repo, bob.public_key(), &TYPENAME, &root.into()).unwrap();
        assert_eq!(nearest(proposal, &mut context), proposal);
        assert_eq!(
            other
                .nearest_identity_doc_at(proposal, &mut context)
                .unwrap()
                .commit,
            accepted
        );
        assert_eq!(nearest(proposal, &mut Default::default()), accepted);
    }

    #[test]
    fn identity_document_lookup_preserves_loading_errors() {
        let fixture = NodeWithRepo::default();
        let repo = &fixture.repo;
        let head = repo.identity_head().unwrap();
        repo.raw()
            .find_reference("refs/rad/id")
            .unwrap()
            .delete()
            .unwrap();

        for result in [repo.identity_doc(), repo.identity_doc_at(head)] {
            let Err(crate::storage::IdentityDocError::Repository(err)) = result else {
                panic!("expected a repository loading error, got {result:?}");
            };
            assert!(err.is_not_found());
        }
    }

    #[test]
    fn legacy_proposal_after_a_dual_revision_is_kept() {
        use crate::cob::object::Storage as _;

        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(200);
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut doc = identity.doc().clone().edit();

        // Alice adds Bob as a delegate; updates now need both votes.
        doc.threshold = 2;
        doc.delegate(bob.public_key().into());
        let r1 = identity
            .update(
                Title::new("Add Bob").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        // Recreate Alice's proposal as a legacy tree-only operation.
        doc.visibility = Visibility::private([]);
        let r2 = identity
            .update(
                Title::new("Make private").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();

        let legacy_proposal = test::cob::as_tree_only(&repo, &node.signer, r2);

        let id = ObjectId::from(identity.root);
        repo.update(node.signer.public_key(), &TYPENAME, &id, &legacy_proposal)
            .unwrap();

        // Alice published the tree-only proposal on her own identity ref.
        let identity = Identity::load(&*repo).unwrap();
        assert_eq!(identity.current, r1);
        assert_eq!(identity.revisions().count(), 3);
        assert_eq!(
            identity.revision(&legacy_proposal).unwrap().state,
            State::Active
        );
    }

    #[test]
    fn identity_replayed_rejected_revision_is_rejected() {
        use crate::cob::object::Storage as _;

        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(200);
        let mallory = SigningKey::mock(201);
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut doc = identity.doc().clone().edit();

        // Alice adds Bob as a delegate with threshold 2.
        doc.threshold = 2;
        doc.delegate(bob.public_key().into());
        let r1 = identity
            .update(
                Title::new("Add Bob").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();
        assert_eq!(identity.current, r1);

        // Alice proposes making the repository private, and Bob rejects it.
        doc.visibility = Visibility::private([]);
        let r2 = identity
            .update(
                Title::new("Make private").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        let mut bob_identity = Identity::load_mut(&*repo, &bob).unwrap();
        let reject_commit_id = bob_identity.reject(r2).unwrap();
        assert_eq!(
            bob_identity.revision(&r2).unwrap().state,
            State::Rejected(RejectedBy::Vote)
        );

        // Mallory takes the tree and tree signature from `r2` and re-parents it
        // on top of Bob's rejection commit to try to resurrect the proposal.
        let replayed =
            test::cob::reparent_as_tree_only(&repo, r2, reject_commit_id, None, 1700000200);

        let id = ObjectId::from(identity.root);
        repo.update(mallory.public_key(), &TYPENAME, &id, &replayed)
            .unwrap();

        let loaded = Identity::load(&*repo).unwrap();
        assert_eq!(loaded.current, r1);
        assert!(
            loaded.revision(&replayed).is_none(),
            "replayed rejected revision must be pruned"
        );
        assert_eq!(
            loaded.revisions().filter(|r| r.is_active()).count(),
            0,
            "no active revisions should exist"
        );
    }

    #[test]
    fn identity_backdated_tree_replay_does_not_destroy_dual_sibling() {
        use crate::cob::object::Storage as _;

        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(200);
        let mallory = SigningKey::mock(201);
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut doc = identity.doc().clone().edit();

        // Alice adds Bob as a delegate with threshold 2 (`r1`, Dual-signed).
        doc.threshold = 2;
        doc.delegate(bob.public_key().into());
        let r1 = identity
            .update(
                Title::new("Add Bob").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        // Alice proposes `r2_abandoned` on `r1`, then we capture its tree+tree_sig
        // before resetting Alice's identity ref back to `r1` so Alice can propose
        // her legitimate `r2_real` sibling on `r1`.
        let mut priv_doc = doc.clone();
        priv_doc.visibility = Visibility::private([]);
        let r2_abandoned = identity
            .update(
                Title::new("Make private").unwrap(),
                "",
                &priv_doc.verified().unwrap(),
            )
            .unwrap();
        let id = ObjectId::from(identity.root);
        repo.update(node.signer.public_key(), &TYPENAME, &id, &r1)
            .unwrap();

        // Alice legitimately proposes `r2_real` (Dual-signed) on `r1`, and Bob
        // accepts it so `r2_real` becomes the accepted head.
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut desc_doc = identity.doc().clone().edit();
        let proj = desc_doc
            .project()
            .unwrap()
            .unwrap()
            .update(None, "Legitimate update".to_owned(), None)
            .unwrap();
        desc_doc.payload.insert(
            crate::identity::doc::PayloadId::project().clone(),
            proj.into(),
        );
        let r2_real = identity
            .update(
                Title::new("Update description").unwrap(),
                "",
                &desc_doc.verified().unwrap(),
            )
            .unwrap();
        let mut bob_identity = Identity::load_mut(&*repo, &bob).unwrap();
        bob_identity.accept(&r2_real).unwrap();
        assert_eq!(Identity::load(&*repo).unwrap().current, r2_real);

        // Mallory replays `r2_abandoned` as a tree-only sibling on `r1` with a
        // backdated timestamp (100). If applied first, it would conflict with `r2_real`.
        let backdated_replay = test::cob::reparent_as_tree_only(&repo, r2_abandoned, r1, None, 100);
        repo.update(mallory.public_key(), &TYPENAME, &id, &backdated_replay)
            .unwrap();

        let loaded = Identity::load(&*repo).unwrap();
        assert_eq!(
            loaded.current, r2_real,
            "backdated tree replay must not cause legitimate Dual sibling to be pruned"
        );
        assert!(loaded.revision(&backdated_replay).is_none());
        assert_eq!(loaded.revision(&r2_real).unwrap().state, State::Accepted);
    }

    #[test]
    fn identity_update_rejected() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(200);
        let eve = SigningKey::mock(201);
        let signer = &node.signer;

        let mut identity = Identity::load_mut(&*repo, signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        let description = "";

        // Let's add another delegate.
        doc.delegate(bob.public_key().into());
        let r1 = identity
            .update(
                cob::Title::new("Identity update").unwrap(),
                description,
                &doc.clone().verified().unwrap(),
            )
            .unwrap();
        assert_eq!(identity.current, r1);

        doc.visibility = Visibility::private([]);
        let r2 = identity
            .update(
                cob::Title::new("Make private").unwrap(),
                description,
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        let mut bob_identity = Identity::load_mut(&*repo, &bob).unwrap();

        // 1/2 rejected means that we can never reach the required 2/2 votes.
        bob_identity.reject(r2).unwrap();
        let r2 = bob_identity.revision(&r2).unwrap();
        assert_eq!(r2.state, State::Rejected(RejectedBy::Vote));

        // Reload so Alice sees r2 is rejected (no longer Active).
        // This allows her to propose a new sibling.
        identity.reload().unwrap();

        // Now let's add another delegate.
        doc.delegate(eve.public_key().into());
        let r3 = identity
            .update(
                cob::Title::new("Add Eve").unwrap(),
                description,
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        bob_identity.reload().unwrap();
        let _ = bob_identity.accept(&r3).unwrap();

        identity.reload().unwrap();
        assert_eq!(identity.current, r3);

        doc.visibility = Visibility::Public;
        let r3 = identity
            .update(
                cob::Title::new("Make public").unwrap(),
                description,
                &doc.verified().unwrap(),
            )
            .unwrap();

        // 1/3 rejected means that we can still reach the 2/3 required votes.
        bob_identity.reject(r3).unwrap();
        let r3 = identity.revision(&r3).unwrap().clone();
        assert_eq!(r3.state, State::Active); // Still active.

        let mut eve_identity = Identity::load_mut(&*repo, &eve).unwrap();

        // 2/3 rejected means that we can no longer reach the 2/3 required votes.
        eve_identity.reject(r3.id).unwrap();
        let r3 = eve_identity.revision(&r3.id).unwrap();
        assert_eq!(r3.state, State::Rejected(RejectedBy::Vote));
    }

    #[test]
    fn identity_updates_concurrent() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();

        alice_doc.delegate(bob.signer.public_key().into());
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.clone().verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);

        let bob_identity = Identity::load(&*bob.repo).unwrap();
        let bob_doc = bob_identity.doc().clone();
        assert!(bob_doc.is_delegate(&bob.signer.public_key().into()));

        // Alice changes the document without making Bob aware.
        alice_doc.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("Change visibility").unwrap(),
                "",
                &alice_doc.clone().clone().verified().unwrap(),
            )
            .unwrap();

        let bob_identity_mut = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        assert_eq!(*bob_identity_mut, bob_identity);
        let mut bob_identity = bob_identity_mut;

        // Bob makes the same change without knowing Alice already did.
        let b1 = bob_identity
            .update(
                cob::Title::new("Make private").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Bob gets Alice's data.
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();
        assert_eq!(bob_identity.current, a1);

        // Alice gets Bob's data.
        // There's not enough votes for either of these proposals to pass.
        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.current, a1);
        assert_eq!(bob_identity.revision(&a2).unwrap().state, State::Active);
        assert_eq!(bob_identity.revision(&b1).unwrap().state, State::Active);

        // Bob must redact his revision, before he accepts Alice's proposal.
        bob_identity.redact(b1).unwrap();
        bob_identity.accept(&a2).unwrap();
        assert_eq!(bob_identity.current, a2);
        assert_eq!(bob_identity.revision(&a1).unwrap().state, State::Accepted);
        assert_eq!(bob_identity.revision(&a2).unwrap().state, State::Accepted);
        assert_eq!(
            bob_identity.revision(&b1).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );
    }

    /// Heartwood's 98c4c81 had two of four votes when its author redacted
    /// it. Both voters then accepted its replacement, 53b40d2.
    #[test]
    fn replay_accepts_sibling_after_redaction() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let alice = &node.signer;
        let bob = SigningKey::mock(200);
        let eve = SigningKey::mock(201);
        let fourth = SigningKey::mock(202);
        let mut identity = Identity::load_mut(&*repo, alice).unwrap();
        let mut doc = identity.doc().clone().edit();
        for signer in [&bob, &eve, &fourth] {
            doc.delegate(signer.public_key().into());
        }
        identity
            .update(
                Title::new("Add delegates").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        doc.rescind(&fourth.public_key().into()).unwrap();
        let first = identity
            .update(
                Title::new("Remove delegate").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();
        Identity::load_mut(&*repo, &bob)
            .unwrap()
            .accept(&first)
            .unwrap();
        identity.reload().unwrap();
        identity.redact(first).unwrap();

        doc.visibility = Visibility::private([]);
        let replacement = Identity::load_mut(&*repo, &eve)
            .unwrap()
            .update(
                Title::new("Remove delegate and make private").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();

        // Replay votes written by older clients regardless of local authoring rules.
        for signer in [alice, &bob] {
            let mut identity = Identity::load_mut(&*repo, signer).unwrap();
            let signature = identity
                .revision(&replacement)
                .unwrap()
                .sign(signer, repo.object_format())
                .unwrap();
            identity
                .transaction("Accept replacement", |tx, _| {
                    tx.accept(replacement, signature)
                })
                .unwrap();
        }

        repo.set_identity_head_to(replacement).unwrap();
        assert_eq!(repo.identity_doc().unwrap().commit, replacement);
        assert_eq!(repo.canonical_identity_doc().unwrap().commit, replacement);
    }

    #[test]
    fn identity_redact_revision() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();

        alice_doc.delegate(bob.signer.public_key().into());
        let a0 = alice_identity.root;
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "Eh.",
                &alice_doc.clone().clone().verified().unwrap(),
            )
            .unwrap();

        alice_doc.visibility = Visibility::private([eve.signer.public_key().into()]);
        let a2 = alice_identity
            .update(
                cob::Title::new("Change visibility").unwrap(),
                "Eh.",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        let a3 = cob::stable::with_advanced_timestamp(|| alice_identity.redact(a2).unwrap());
        assert!(alice_identity.revision(&a1).is_some());
        assert_eq!(alice_identity.timeline, vec![a0, a1, a2, a3]);

        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let b1 = cob::stable::with_advanced_timestamp(|| bob_identity.accept(&a2).unwrap());

        assert_eq!(bob_identity.timeline, vec![a0, a1, a2, b1]);
        assert_eq!(bob_identity.revision(&a2).unwrap().state, State::Accepted);
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();

        assert_eq!(bob_identity.timeline, vec![a0, a1, a2, a3, b1]);
        assert_eq!(
            bob_identity.revision(&a2).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );
        assert_eq!(bob_identity.current, a1);
    }

    #[test]
    fn redact_parent_cascades() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        // Alice adds Bob.
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice proposes A₂. Since there are 2 delegates now, it stays Active.
        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("A₂").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();

        // Bob fetches and proposes B₁ as a child of A₂.
        bob.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();

        let mut bob_doc = bob_identity.doc().clone().edit();
        bob_doc.visibility = Visibility::private([alice.signer.public_key().into()]);

        // We use a manual transaction to force B₁ to be a child of the Active A₂,
        // rather than the Accepted A₁.
        let b1 = bob_identity
            .transaction("B₁", |tx, repo| {
                *tx = Transaction::new_revision(
                    cob::Title::new("B₁").unwrap(),
                    "",
                    &bob_doc.verified().unwrap(),
                    Some(a2),
                    repo,
                    &bob.signer,
                )?;
                Ok(())
            })
            .unwrap();

        // Alice redacts A₂.
        alice_identity.redact(a2).unwrap();

        // Bob fetches Alice's redaction.
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();

        //     b1   (Propose "B₁") 1/2 (RedactedBy::Parent due to parent A₂ being redacted)
        //     |
        //     a2   (Propose "A₂") 1/2 (RedactedBy::Author by Alice)
        //     |
        //     a1   (Add Bob) 1/1 (Accepted)
        //     |
        //     a0

        assert_eq!(
            bob_identity.revision(&a2).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );
        assert_eq!(
            bob_identity.revision(&b1).unwrap().state,
            State::Redacted(RedactedBy::Parent)
        );
    }

    /// When a sibling revision is accepted, competing siblings from other
    /// delegates are rejected with `Rejected(Sibling)`.
    #[test]
    fn accepted_sibling_causes_rejection() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();

        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());

        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "Eh#!",
                &alice_doc.clone().verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);

        // Bob proposes b1.
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut bob_doc = bob_identity.doc().clone().edit();
        bob_doc.visibility = Visibility::private([]);
        let b1 = cob::stable::with_advanced_timestamp(|| {
            bob_identity
                .update(
                    cob::Title::new("Make private").unwrap(),
                    "",
                    &bob_doc.verified().unwrap(),
                )
                .unwrap()
        });

        // Eve proposes e1 (a competing sibling from a different delegate).
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        let mut eve_doc = eve_identity.doc().clone().edit();
        eve_doc.visibility = Visibility::private([eve.signer.public_key().into()]);
        let e1 = cob::stable::with_advanced_timestamp(|| {
            eve_identity
                .update(
                    cob::Title::new("Change visibility").unwrap(),
                    "",
                    &eve_doc.verified().unwrap(),
                )
                .unwrap()
        });

        // Eve fetches Bob's proposal. She redacts her own proposal e1
        // before accepting Bob's b1 (sibling-accept invariant).
        eve.repo.fetch(bob);
        eve_identity.reload().unwrap();
        cob::stable::with_advanced_timestamp(|| eve_identity.redact(e1).unwrap());
        cob::stable::with_advanced_timestamp(|| eve_identity.accept(&b1).unwrap());

        // b1 is accepted (Bob + Eve = 2/3), becomes current.
        assert_eq!(eve_identity.current, b1);
        // e1 was redacted by Eve.
        assert_eq!(
            eve_identity.revision(&e1).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );
    }

    #[test]
    fn remove_delegate_concurrent() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();

        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        assert_eq!(alice_doc.delegates.len(), 3);

        let a0 = alice_identity.root;
        let a1 = alice_identity // Change description to change traversal order.
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "Eh#!",
                &alice_doc.clone().verified().unwrap(),
            )
            .unwrap();

        alice_doc.rescind(&eve.signer.public_key().into()).unwrap();
        assert_eq!(alice_doc.delegates.len(), 2);

        let a2 = alice_identity
            .update(
                cob::Title::new("Remove Eve").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(eve);
        bob.repo.fetch(alice);
        eve.repo.fetch(bob);

        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let b1 = cob::stable::with_advanced_timestamp(|| bob_identity.accept(&a2).unwrap());
        assert_eq!(bob_identity.current, a2);

        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        let mut eve_doc = eve_identity.doc().clone().edit();
        eve_doc.visibility = Visibility::private([eve.signer.public_key().into()]);
        let e1 = cob::stable::with_advanced_timestamp(|| {
            eve_identity
                .update(
                    cob::Title::new("Change visibility").unwrap(),
                    "",
                    &eve_doc.verified().unwrap(),
                )
                .unwrap()
        });
        // Eve's revision is active.
        assert_eq!(eve_identity.timeline, vec![a0, a1, a2, e1]);
        assert!(eve_identity.revision(&e1).unwrap().is_active());

        //  b1      (Accept "Remove Eve") 2/2
        //  |  e1   (Change visibility)
        //  | /
        //  a2      (Propose "Remove Eve") 1/2
        //  |
        //  a1      (Add Bob and Eve)
        //  |
        //  a0

        eve.repo.fetch(bob);
        eve_identity.reload().unwrap();
        // Now that Eve reloaded, since Bob's vote to remove Eve went through first (b1 < e1),
        // her revision is no longer valid.
        assert_eq!(eve_identity.timeline, vec![a0, a1, a2, b1, e1]);
        assert_eq!(
            eve_identity.revision(&e1).unwrap().state,
            State::Rejected(RejectedBy::Sibling(a2))
        );
        assert!(!eve_identity.is_delegate(&eve.signer.public_key().into()));
    }

    #[test]
    fn duplicate_verdict_preserves_the_original_vote() {
        use crate::cob::test::SignerOpExt as _;

        let NodeWithRepo { mut node, repo } = NodeWithRepo::default();
        let mut bob = SigningKey::mock(32);
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.delegate(bob.did());
        doc.delegate(SigningKey::mock(33).did());
        identity
            .update(
                Title::new("Add delegates").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.visibility = Visibility::private([]);
        let revision = identity
            .update(
                Title::new("Make private").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        let mut identity = Identity::load(&*repo).unwrap();
        let format = repo.object_format();
        let reject = Action::RevisionReject { revision };
        let signature = identity
            .revision(&revision)
            .unwrap()
            .sign(&bob, format)
            .unwrap();
        identity
            .op(bob.op::<Identity>([reject.clone()], format), [], &*repo)
            .unwrap();

        // Replay prunes a failed operation without rolling back the object.
        let before = identity.clone();
        for duplicate in [
            node.signer.op::<Identity>([reject], format),
            bob.op::<Identity>(
                [Action::RevisionAccept {
                    revision,
                    signature,
                }],
                format,
            ),
        ] {
            assert!(matches!(
                identity.op(duplicate, [], &*repo),
                Err(ApplyError::DuplicateVerdict)
            ));
            assert_eq!(identity, before);
        }
    }

    #[test]
    fn reject_concurrent() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();

        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        let a0 = alice_identity.root;
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "Eh!#",
                &alice_doc.clone().verified().unwrap(),
            )
            .unwrap();

        alice_doc.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("Change visibility").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(eve);
        bob.repo.fetch(alice);
        eve.repo.fetch(bob);

        // Bob accepts alice's revision.
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let b1 = cob::stable::with_advanced_timestamp(|| bob_identity.accept(&a2).unwrap());

        // Eve rejects the revision, not knowing.
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        let e1 = cob::stable::with_advanced_timestamp(|| eve_identity.reject(a2).unwrap());
        assert!(eve_identity.revision(&a2).unwrap().is_active());

        // Then she submits a new revision.
        let mut eve_doc = eve_identity.doc().clone().edit();
        eve_doc.visibility = Visibility::private([eve.signer.public_key().into()]);
        let e2 = eve_identity
            .update(
                cob::Title::new("Change visibility").unwrap(),
                "",
                &eve_doc.verified().unwrap(),
            )
            .unwrap();

        let eve_revision = eve_identity.revision(&e2).unwrap();
        assert_eq!(eve_revision.state, State::Active);
        assert_eq!(eve_revision.parent, Some(a1));

        //     e2   (Propose "Change visibility") 1/3
        //     |
        //     e1   (Reject "Change visibility")  1/3
        //  b1 |    (Accept "Change visibility")  2/3
        //  | /
        //  a2      (Propose "Change visibility") 1/3
        //  |
        //  a1      (Add Bob and Eve) 1/1
        //  |
        //  a0

        // Though the rules are that you cannot reject an already accepted revision,
        // since this update was done concurrently there was no way of knowing. Therefore,
        // an error shouldn't be returned. We simply ignore the rejection.

        eve.repo.fetch(bob);
        eve_identity.reload().unwrap();
        assert_eq!(eve_identity.timeline, vec![a0, a1, a2, b1, e1, e2]);

        // Her revision is there, but rejected, since a sibling revision was already accepted.
        let e2 = eve_identity.revision(&e2).unwrap();
        assert_eq!(e2.state, State::Rejected(RejectedBy::Sibling(a2)));
        assert!(eve_identity.revision(&a2).unwrap().is_accepted());
    }

    #[test]
    fn identity_updates_concurrent_outdated() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();

        alice.repo.fetch(bob);
        alice.repo.fetch(eve);
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        let a0 = alice_identity.root;
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);

        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut bob_doc = bob_identity.doc().clone().edit();
        assert!(bob_doc.is_delegate(&bob.signer.public_key().into()));

        //  a2 e1
        //  | /
        //  b1
        //  |
        //  a1
        //  |
        //  a0

        // Bob and Alice change the document visibility. Eve is not aware.
        bob_doc.visibility = Visibility::private([]);
        let b1 = bob_identity
            .update(
                cob::Title::new("Change visibility #1").unwrap(),
                "",
                &bob_doc.verified().unwrap(),
            )
            .unwrap();

        alice.repo.fetch(bob);
        eve.repo.fetch(bob);

        // In the meantime, Eve does the same thing on her side.
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        let mut eve_doc = eve_identity.doc().clone().edit();
        eve_doc.visibility = Visibility::private([]);
        let e1 = eve_identity
            .update(
                cob::Title::new("Change visibility #2").unwrap(),
                "Woops",
                &eve_doc.verified().unwrap(),
            )
            .unwrap();
        assert_eq!(eve_identity.revisions().count(), 4);
        assert_eq!(eve_identity.revision(&e1).unwrap().state, State::Active);

        alice_identity.reload().unwrap();
        let a2 = cob::stable::with_advanced_timestamp(|| alice_identity.accept(&b1).unwrap());

        eve.repo.fetch(alice);

        eve_identity.reload().unwrap();

        assert_eq!(eve_identity.timeline, vec![a0, a1, b1, e1, a2]);
        assert_eq!(
            eve_identity.revision(&e1).unwrap().state,
            State::Rejected(RejectedBy::Sibling(b1))
        );
    }

    #[test]
    fn cascading_rejections() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);

        // Bob proposes B1 (child of A1, the current revision).
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut bob_doc = bob_identity.doc().clone().edit();
        bob_doc.visibility = Visibility::private([]);
        let b1 = bob_identity
            .update(
                cob::Title::new("B1").unwrap(),
                "",
                &bob_doc.clone().verified().unwrap(),
            )
            .unwrap();

        // Bob proposes B2 as a **child of B1** (not A1).
        // We use a manual transaction to set B1 as the parent, since `update()`
        // always uses `self.current` (= A1, because B1 hasn't been accepted).
        let mut bob_doc2 = bob_doc.clone();
        bob_doc2.visibility = Visibility::private([bob.signer.public_key().into()]);
        let b2 = bob_identity
            .transaction("B2", |tx, repo| {
                *tx = Transaction::new_revision(
                    cob::Title::new("B2").unwrap(),
                    "",
                    &bob_doc2.verified().unwrap(),
                    Some(b1),
                    repo,
                    &bob.signer,
                )?;
                Ok(())
            })
            .unwrap();

        // Eve proposes E1 (child of A1, sibling of B1).
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        let mut eve_doc = eve_identity.doc().clone().edit();
        eve_doc.visibility = Visibility::private([eve.signer.public_key().into()]);
        let e1 = eve_identity
            .update(
                cob::Title::new("E1").unwrap(),
                "",
                &eve_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice accepts E1 → E1 reaches 2/3 → adopted.
        alice.repo.fetch(eve);
        alice_identity.reload().unwrap();
        alice_identity.accept(&e1).unwrap();

        // Eve syncs with everyone.
        eve.repo.fetch(bob);
        eve.repo.fetch(alice);
        eve_identity.reload().unwrap();

        //     b2   (Propose "B2")  [Rejected(Parent) — cascaded from B1]
        //     |
        //     b1   (Propose "B1")  [Rejected(Sibling(E1)) — sibling E1 accepted]
        //  e1 |    (Propose "E1")  [Accepted, 2/3]
        //  | /
        //  a1      (Add Bob and Eve)
        //  |
        //  a0

        assert_eq!(eve_identity.current, e1);
        assert_eq!(eve_identity.revision(&e1).unwrap().state, State::Accepted);
        // B1 is rejected because its sibling E1 was accepted.
        assert_eq!(
            eve_identity.revision(&b1).unwrap().state,
            State::Rejected(RejectedBy::Sibling(e1))
        );
        // B2 is rejected because its **parent** B1 was rejected (cascading).
        assert_eq!(
            eve_identity.revision(&b2).unwrap().state,
            State::Rejected(RejectedBy::Parent)
        );

        // Verify convergence across all nodes.
        alice.repo.fetch(bob);
        bob.repo.fetch(alice);
        bob.repo.fetch(eve);

        alice_identity.reload().unwrap();
        bob_identity.reload().unwrap();

        assert_eq!(alice_identity.current, e1);
        assert_eq!(
            alice_identity.revision(&b1).unwrap().state,
            State::Rejected(RejectedBy::Sibling(e1))
        );
        assert_eq!(
            alice_identity.revision(&b2).unwrap().state,
            State::Rejected(RejectedBy::Parent)
        );

        assert_eq!(bob_identity.current, e1);
        assert_eq!(
            bob_identity.revision(&b1).unwrap().state,
            State::Rejected(RejectedBy::Sibling(e1))
        );
        assert_eq!(
            bob_identity.revision(&b2).unwrap().state,
            State::Rejected(RejectedBy::Parent)
        );
    }

    #[test]
    fn terminal_states_concurrent() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);

        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();

        bob_identity.accept(&a1).unwrap();
        eve_identity.accept(&a1).unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.revision(&a1).unwrap().state, State::Accepted);

        alice.repo.fetch(eve);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.revision(&a1).unwrap().state, State::Accepted);

        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("A2").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);
        bob_identity.reload().unwrap();
        eve_identity.reload().unwrap();

        bob_identity.reject(a2).unwrap();
        eve_identity.reject(a2).unwrap();

        alice.repo.fetch(bob);
        alice.repo.fetch(eve);
        alice_identity.reload().unwrap();
        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            State::Rejected(RejectedBy::Vote)
        );

        //  a2      (Propose "A2") 1/3 (Rejected by Bob and Eve)
        //  |
        //  a1      (Add Bob and Eve) 3/3 (Accepted by Alice, Bob, Eve)
        //  |
        //  a0

        // Alice tries to accept the rejected revision
        alice_identity.accept(&a2).unwrap();
        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            State::Rejected(RejectedBy::Vote)
        );
    }

    #[test]
    fn identity_cannot_redact_terminal_states() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        bob_identity.accept(&a1).unwrap();
        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();

        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("A2").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();

        bob_identity.accept(&a2).unwrap();
        alice_identity.redact(a2).unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();

        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );

        let mut alice_doc3 = alice_identity.doc().clone().edit();
        alice_doc3.visibility = Visibility::private([alice.signer.public_key().into()]);
        let a3 = alice_identity
            .update(
                cob::Title::new("A3").unwrap(),
                "",
                &alice_doc3.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();
        bob_identity.accept(&a3).unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.revision(&a3).unwrap().state, State::Accepted);

        alice_identity.redact(a3).unwrap();
        assert_eq!(alice_identity.revision(&a3).unwrap().state, State::Accepted);

        let mut alice_doc4 = alice_identity.doc().clone().edit();
        alice_doc4.visibility = Visibility::private([]);
        let a4 = alice_identity
            .update(
                cob::Title::new("A4").unwrap(),
                "",
                &alice_doc4.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();
        bob_identity.reject(a4).unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(
            alice_identity.revision(&a4).unwrap().state,
            State::Rejected(RejectedBy::Vote)
        );

        //  a4      (Propose "A4") 1/2 (Rejected by Bob) -> Redact attempt ignored
        //  |
        //  a3      (Propose "A3") 2/2 (Accepted by Alice, Bob) -> Redact attempt ignored
        //  | \
        //  |  a2   (Propose "A2") 1/2 (Redacted by Alice concurrently with Bob's Accept)
        //  | /
        //  a1      (Add Bob) 2/2 (Accepted by Alice, Bob)
        //  |
        //  a0

        alice_identity.redact(a4).unwrap();
        assert_eq!(
            alice_identity.revision(&a4).unwrap().state,
            State::Rejected(RejectedBy::Vote)
        );
    }

    /// A previously accepted revision that is no longer the current revision
    /// cannot be redacted. It was part of the canonical history and its state
    /// should be immutable.
    #[test]
    fn cannot_redact_previously_accepted_revision() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let a1 = alice_identity
            .update(
                cob::Title::new("A₁").unwrap(),
                "Add Bob",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // A₁ is accepted by Bob, thus reaches 2/2 votes, is accepted
        // and becomes the current revision.
        bob.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        bob_identity.accept(&a1).unwrap();
        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.current, a1);
        assert_eq!(alice_identity.revision(&a1).unwrap().state, State::Accepted);

        // A₂ is proposed and accepted, is acceptedy by Bob, thus reaches 2/2 votes,
        // is accepted, and becomes the current revision, superseding A₁.
        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("A₂").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();
        bob_identity.accept(&a2).unwrap();
        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.current, a2);

        // A₁ is now previously accepted but not current anymore.
        //
        //  A₂   [Accepted, current]
        //  |
        //  A₁   [Accepted, previously current]
        //  |
        //  A₀
        assert_eq!(alice_identity.revision(&a1).unwrap().state, State::Accepted);
        assert_ne!(alice_identity.current, a1);

        // Attempting to redact A₁ should be silently ignored.
        alice_identity.redact(a1).unwrap();
        assert_eq!(alice_identity.revision(&a1).unwrap().state, State::Accepted);
        assert_eq!(alice_identity.current, a2);
    }

    /// When Alice redacts a revision and Bob concurrently accepts it,
    /// the outcome depends on CRDT evaluation order (timestamp-based).
    /// Regardless of which node syncs first, both must converge.
    #[test]
    fn concurrent_redact_and_accept_converge() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        // Setup: Alice adds Bob as delegate. A₁ is auto-accepted (1/1 votes).
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let a1 = alice_identity
            .update(
                cob::Title::new("A₁").unwrap(),
                "Add Bob",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();
        assert_eq!(alice_identity.current, a1);

        // Alice proposes A₂. With 2 delegates, needs 2/2 votes. Stays Active.
        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("A₂").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();

        // Bob fetches and sees A₂.
        bob.repo.fetch(alice);

        // Concurrent actions (no sync between them):
        // Alice redacts A₂ (timestamp T).
        let _a3 = cob::stable::with_advanced_timestamp(|| alice_identity.redact(a2).unwrap());

        // Bob accepts A₂ (timestamp T+1, later than Alice's redaction).
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let _b1 = cob::stable::with_advanced_timestamp(|| bob_identity.accept(&a2).unwrap());

        // Before sync: each node has a different local view.
        // Alice: A₂ is Redacted(Author), current = A₁.
        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );
        assert_eq!(alice_identity.current, a1);

        // Bob: A₂ is Accepted (2/2 votes locally), current = A₂.
        assert_eq!(bob_identity.revision(&a2).unwrap().state, State::Accepted);
        assert_eq!(bob_identity.current, a2);

        // Now sync: Bob fetches Alice, Alice fetches Bob.
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();

        // After sync: both must agree.
        // The redaction (earlier timestamp) is processed before the accept.
        // When the accept is processed, A₂ is already Redacted → accept is skipped.
        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            bob_identity.revision(&a2).unwrap().state,
            "Alice and Bob must agree on A₂'s state"
        );
        assert_eq!(
            alice_identity.current, bob_identity.current,
            "Alice and Bob must agree on the current revision"
        );

        // The redaction wins (earlier timestamp), so current reverts to A₁.
        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            State::Redacted(RedactedBy::Author)
        );
        assert_eq!(alice_identity.current, a1);
    }

    /// Companion to `concurrent_redact_and_accept_converge`: here Bob
    /// acts first (earlier timestamp) and Alice redacts second (later
    /// timestamp). The accept is processed first and wins.
    #[test]
    fn concurrent_accept_before_redact_converge() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("A₁").unwrap(),
                "Add Bob",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([]);
        let a2 = alice_identity
            .update(
                cob::Title::new("A₂").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);

        // Bob accepts FIRST (earlier timestamp).
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let _b1 = cob::stable::with_advanced_timestamp(|| bob_identity.accept(&a2).unwrap());

        // Alice redacts SECOND (later timestamp).
        let _a3 = cob::stable::with_advanced_timestamp(|| alice_identity.redact(a2).unwrap());

        // Sync both directions.
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();

        // Both must agree.
        assert_eq!(
            alice_identity.revision(&a2).unwrap().state,
            bob_identity.revision(&a2).unwrap().state,
            "Alice and Bob must agree on A₂'s state"
        );
        assert_eq!(
            alice_identity.current, bob_identity.current,
            "Alice and Bob must agree on the current revision"
        );

        // The accept (earlier timestamp) is processed first.
        // A₂ reaches 2/2 votes → Accepted. Current becomes A₂.
        // Then the redaction is processed: A₂ is Accepted (not Active) → skipped.
        assert_eq!(alice_identity.revision(&a2).unwrap().state, State::Accepted);
        assert_eq!(alice_identity.current, a2);
    }

    #[test]
    fn valid_identity() {
        let tempdir = tempfile::tempdir().unwrap();
        let mut rng = fastrand::Rng::new();

        let alice = SigningKey::mock(rng.usize(..));
        let bob = SigningKey::mock(rng.usize(..));
        let eve = SigningKey::mock(rng.usize(..));

        let storage = Storage::open(tempdir.path().join("storage"), fixtures::user()).unwrap();
        let (id, _, _, _) =
            fixtures::project(tempdir.path().join("copy"), &storage, &alice).unwrap();

        // Bob and Eve fork the project from Alice.
        rad::fork_remote(id, alice.public_key(), &bob, &storage).unwrap();
        rad::fork_remote(id, alice.public_key(), &eve, &storage).unwrap();

        let repo = storage.repository(id).unwrap();
        let mut identity = Identity::load_mut(&repo, &alice).unwrap();
        let doc = identity.doc().clone();
        let prj = doc.project().unwrap().unwrap();
        let mut doc = doc.edit();

        // Make a change to the description and sign it.
        let desc = prj.description().to_owned() + "!";
        let prj = prj.update(None, desc, None).unwrap();
        doc.payload
            .insert(PayloadId::project().clone(), prj.clone().into());
        identity
            .update(
                cob::Title::new("Update description").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        // Add Bob as a delegate, and sign it.
        doc.delegate(bob.public_key().into());
        doc.threshold = 2;
        identity
            .update(
                cob::Title::new("Add bob").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        // Add Eve as a delegate.
        doc.delegate(eve.public_key().into());

        // Update with both Bob and Alice's signature.
        let revision = identity
            .update(
                cob::Title::new("Add eve").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();

        let mut bob_identity = Identity::load_mut(&repo, &bob).unwrap();
        bob_identity.accept(&revision).unwrap();

        // Update description again with signatures by Eve and Bob.
        let desc = prj.description().to_owned() + "?";
        let prj = prj.update(None, desc, None).unwrap();
        doc.payload.insert(PayloadId::project().clone(), prj.into());
        let revision = bob_identity
            .update(
                cob::Title::new("Update description again").unwrap(),
                "Bob's repository",
                &doc.verified().unwrap(),
            )
            .unwrap();

        let mut eve_identity = Identity::load_mut(&repo, &eve).unwrap();
        eve_identity.accept(&revision).unwrap();
        repo.set_identity_head_to(eve_identity.current).unwrap();

        let identity: Identity = Identity::load(&repo).unwrap();
        let root = repo.identity_root().unwrap();
        let doc = repo.identity_doc_at(revision).unwrap();

        assert_eq!(identity.signatures().count(), 2);
        assert_eq!(identity.revisions().count(), 5);
        assert_eq!(RepoId::from(identity.root().blob), id);
        assert_eq!(identity.root().id, root);
        assert_eq!(identity.current().blob, doc.blob);
        assert_eq!(identity.current().description.as_str(), "Bob's repository");
        assert_eq!(identity.head(), revision);
        assert_eq!(identity.doc(), &*doc);
        assert_eq!(
            identity.doc().project().unwrap().unwrap().description(),
            "Acme's repository!?"
        );

        assert_eq!(
            doc.project().unwrap().unwrap().description(),
            "Acme's repository!?"
        );
    }

    #[test]
    fn evaluates_queued_children() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        // Setup. Alice, Bob, and Eve are delegates. Majority required is 2.
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        let a0 = alice_identity
            .update(
                cob::Title::new("Add Bob and Eve").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        bob_identity.accept(&a0).unwrap();
        eve_identity.accept(&a0).unwrap();

        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();
        assert_eq!(alice_identity.current, a0);

        // Alice proposes A1 and B1
        let mut doc_a1 = alice_identity.doc().clone().edit();
        doc_a1.visibility = Visibility::private([]);
        let a1 = alice_identity
            .update(
                cob::Title::new("A1").unwrap(),
                "",
                &doc_a1.clone().verified().unwrap(),
            )
            .unwrap();

        let mut doc_b1 = doc_a1.clone();
        doc_b1.visibility = Visibility::private([bob.signer.public_key().into()]);
        let b1 = alice_identity
            .transaction("B1", |tx, repo| {
                *tx = Transaction::new_revision(
                    cob::Title::new("B1").unwrap(),
                    "",
                    &doc_b1.verified().unwrap(),
                    Some(a1),
                    repo,
                    &alice.signer,
                )?;
                Ok(())
            })
            .unwrap();

        // Bob fetches and accepts B1.
        // B1 now has 2 votes (Alice + Bob). The majority required is 2.
        // However, B1's parent (A1) is not yet accepted.
        bob.repo.fetch(alice);
        bob_identity.reload().unwrap();
        bob_identity.accept(&b1).unwrap();

        // B1 is queued and not yet accepted
        assert_eq!(bob_identity.revision(&b1).unwrap().state, State::Active);

        // Bob accepts A1.
        // A1 reaches 2 votes and is Accepted.
        // B1 already has 2 votes, so it should be
        // automatically accepted.
        //
        //     b1   [Accepted, 2/2 votes]
        //     |
        //     a1   [Accepted, 2/2 votes]
        //     |
        //     a0   [Accepted]
        let head = bob.repo.identity_head().unwrap();
        bob_identity.accept(&a1).unwrap();

        assert_eq!(bob_identity.revision(&a1).unwrap().state, State::Accepted);

        assert_eq!(bob_identity.revision(&b1).unwrap().state, State::Accepted);
        assert_eq!(bob_identity.current, b1);
        assert_eq!(bob.repo.identity_head().unwrap(), head);
        // The caller synchronizes `rad/id` with the adopted child, not A1.
        bob.repo.set_identity_head_to(bob_identity.current).unwrap();
        assert_eq!(bob.repo.identity_head().unwrap(), b1);
    }

    #[test]
    fn identity_update_leaves_identity_head_unchanged() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let head = repo.identity_head().unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.visibility = Visibility::private([]);
        let revision = identity
            .update(
                Title::new("Make private").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();

        // Adoption changes the COB state; updating `rad/id` is up to the caller.
        assert_eq!(identity.current, revision);
        assert_eq!(repo.identity_head().unwrap(), head);
        repo.set_identity_head_to(identity.current).unwrap();
        assert_eq!(repo.identity_head().unwrap(), revision);
    }

    /// When a revision is adopted that changes the delegate set, the majority
    /// threshold may change. Queued children should be re-evaluated under the
    /// new quorum rules.
    ///
    /// This test exercises the case where a delegate is removed, lowering
    /// the majority from 3 (for 4 delegates) to 2 (for 3 delegates), which
    /// enables a queued child to be automatically adopted.
    #[test]
    fn evaluates_queued_children_with_new_delegate() {
        use crate::test::setup::{Node, NodeRepo};
        use tempfile::tempdir;

        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        // Create Dave as a 4th participant.
        let mut dave_node = Node::new(tempdir().unwrap(), SigningKey::mock(3), "dave");
        dave_node.clone(network.rid, alice);
        let dave_repo = NodeRepo {
            repo: dave_node.storage.repository(network.rid).unwrap(),
            checkout: None,
        };

        // A1: Alice adds Bob, Eve, and Dave as delegates.
        // Alice is the sole delegate, so this is auto-accepted.
        // Result: 4 delegates {Alice, Bob, Eve, Dave}, majority = 3.
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        alice_doc.delegate(dave_node.signer.public_key().into());
        let a1 = alice_identity
            .update(
                cob::Title::new("Add Bob, Eve, and Dave").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();
        assert_eq!(alice_identity.current, a1);
        assert_eq!(alice_identity.doc().delegates().len(), 4);

        // Sync everyone.
        bob.repo.fetch(alice);
        eve.repo.fetch(alice);
        dave_repo.fetch(alice);

        // A2: Alice proposes removing Dave.
        // Under A1's rules (4 delegates), majority = 3. Alice has 1 vote. Active.
        let mut doc_a2 = alice_identity.doc().clone().edit();
        doc_a2
            .rescind(&dave_node.signer.public_key().into())
            .unwrap();
        let a2 = alice_identity
            .update(
                cob::Title::new("Remove Dave").unwrap(),
                "",
                &doc_a2.clone().verified().unwrap(),
            )
            .unwrap();
        assert_eq!(alice_identity.revision(&a2).unwrap().state, State::Active);

        // B1: Alice proposes a child of A2 (changes visibility).
        // B1's parent is A2 (Active, not current), so we use a manual transaction.
        let mut doc_b1 = doc_a2.clone();
        doc_b1.visibility = Visibility::private([]);
        let b1 = alice_identity
            .transaction("B1", |tx, repo| {
                *tx = Transaction::new_revision(
                    cob::Title::new("B1: Change visibility").unwrap(),
                    "",
                    &doc_b1.verified().unwrap(),
                    Some(a2),
                    repo,
                    &alice.signer,
                )?;
                Ok(())
            })
            .unwrap();

        // Bob fetches Alice's changes and accepts B1.
        // B1 now has 2 votes (Alice + Bob). Both are delegates in A2's doc.
        // But B1's parent A2 is not yet current, so B1 stays Active.
        bob.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        bob_identity.accept(&b1).unwrap();
        assert_eq!(bob_identity.revision(&b1).unwrap().state, State::Active);

        // Bob accepts A2. A2 now has 2/4 votes. Still needs 3.
        bob_identity.accept(&a2).unwrap();
        assert_eq!(bob_identity.revision(&a2).unwrap().state, State::Active);

        // Eve fetches from Alice and Bob, then accepts A2.
        // A2 reaches 3/4 votes (Alice + Bob + Eve) → adopted!
        // A2's doc has 3 delegates {Alice, Bob, Eve}, majority = 2.
        // Re-evaluate children: B1 has 2 votes (Alice + Bob), 2 >= 2 → adopted!
        //
        //     b1   [Accepted, 2 votes (Alice + Bob), majority 2 under A2's doc]
        //     |
        //     a2   [Accepted, 3 votes (Alice + Bob + Eve), majority 3 under A1's doc]
        //     |
        //     a1   [Accepted, 4 delegates]
        //     |
        //     a0
        eve.repo.fetch(alice);
        eve.repo.fetch(bob);
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        eve_identity.accept(&a2).unwrap();

        assert_eq!(eve_identity.revision(&a2).unwrap().state, State::Accepted);
        assert_eq!(eve_identity.doc().delegates().len(), 3);
        assert_eq!(eve_identity.revision(&b1).unwrap().state, State::Accepted);
        assert_eq!(eve_identity.current, b1);
    }

    /// Demonstrates that authorization to vote on a revision is strictly governed
    /// by its parent, not by the currently accepted identity document.
    #[test]
    fn authorization_based_on_parent_not_current() {
        use crate::test::setup::{Node, NodeRepo};
        use tempfile::tempdir;

        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;

        // Create Dave as a 4th participant.
        let mut dave_node = Node::new(tempdir().unwrap(), SigningKey::mock(3), "dave");
        dave_node.clone(network.rid, alice);
        let dave_repo = NodeRepo {
            repo: dave_node.storage.repository(network.rid).unwrap(),
            checkout: None,
        };

        // Revision A₁ lists 4 delegates: Alice, Bob, Eve, and Dave.
        // Since alice is the only delegate initially, A₁ is immediately accepted
        // and becomes the current revision.
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        alice_doc.delegate(dave_node.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("A₁").unwrap(),
                "Add Bob, Eve, and Dave",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        bob.repo.fetch(alice);
        eve.repo.fetch(alice);
        dave_repo.fetch(alice);

        // Revision A₂ lists 3 delegates: Alice, Bob, and Eve.
        // Dave is removed in this proposal.
        let mut doc_a2 = alice_identity.doc().clone().edit();
        doc_a2
            .rescind(&dave_node.signer.public_key().into())
            .unwrap();
        let a2 = alice_identity
            .update(
                cob::Title::new("A₂").unwrap(),
                "Remove Dave",
                &doc_a2.clone().verified().unwrap(),
            )
            .unwrap();

        // Revision A₃ is a child of A₂.
        // Note that at this point, A₁ is still the currently accepted revision,
        // meaning Dave is a delegate according to the currently accepted revision.
        let mut doc_a3 = doc_a2.clone();
        doc_a3.visibility = Visibility::private([]);
        let a3 = alice_identity
            .transaction("A₃", |tx, repo| {
                *tx = Transaction::new_revision(
                    cob::Title::new("A₃").unwrap(),
                    "Set visibility to private",
                    &doc_a3.verified().unwrap(),
                    Some(a2),
                    repo,
                    &alice.signer,
                )?;
                Ok(())
            })
            .unwrap();

        // Dave fetches and attempts to accept A₃.
        // Even though Dave is a delegate in the currently accepted revision (A₁),
        // authorization is governed by the parent of A₃, which is A₂.
        // Because A₂ removed Dave, this action must error.
        dave_repo.fetch(alice);
        let mut dave_identity = Identity::load_mut(&*dave_repo, &dave_node.signer).unwrap();

        let err = dave_identity.accept(&a3).unwrap_err();
        let is_unauthorized =
            std::iter::successors::<&dyn std::error::Error, _>(Some(&err), |err| err.source()).any(
                |source| {
                    matches!(
                        source.downcast_ref::<ApplyError>(),
                        Some(ApplyError::NonDelegateUnauthorized { .. })
                    )
                },
            );

        assert!(
            is_unauthorized,
            "Dave should be unauthorized because he was removed in the parent (A₂). Actual error: {err:?}"
        );
    }

    #[test]
    fn has_accepted_active_sibling_returns_true_when_sibling_accepted() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        // Setup: Alice adds Bob as delegate.
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice proposes a revision (child of current). Alice has an implicit accept.
        let mut doc1 = alice_identity.doc().clone().edit();
        doc1.visibility = Visibility::private([]);
        let child = alice_identity
            .update(
                cob::Title::new("Child 1").unwrap(),
                "",
                &doc1.verified().unwrap(),
            )
            .unwrap();

        let alice_did: Did = alice.signer.public_key().into();
        assert_eq!(
            alice_identity.has_accepted_active_sibling(&alice_identity.current, &alice_did),
            Some(child)
        );

        let bob_did: Did = bob.signer.public_key().into();
        assert_eq!(
            alice_identity.has_accepted_active_sibling(&alice_identity.current, &bob_did),
            None
        );
    }

    /// Old histories may contain a delegate explicitly accepting two
    /// siblings. The evaluation layer must handle this gracefully by
    /// silently skipping the second accept — the vote must not be recorded.
    #[test]
    fn evaluation_skips_sibling_accept_in_old_history() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Bob proposes child_a (gets implicit accept).
        bob.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut bob_doc = bob_identity.doc().clone().edit();
        bob_doc.visibility = Visibility::private([]);
        let child_a = bob_identity
            .update(
                cob::Title::new("Child A").unwrap(),
                "",
                &bob_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice proposes child_b (sibling, gets implicit accept).
        let mut alice_doc2 = alice_identity.doc().clone().edit();
        alice_doc2.visibility = Visibility::private([alice.signer.public_key().into()]);
        let _child_b = alice_identity
            .update(
                cob::Title::new("Child B").unwrap(),
                "",
                &alice_doc2.verified().unwrap(),
            )
            .unwrap();

        // Alice fetches Bob's child_a and explicitly accepts it
        // (simulating old history — she already has an accept on child_b).
        alice.repo.fetch(bob);
        alice_identity.reload().unwrap();

        // Use transaction to bypass the API guard (simulating old history).
        let format = alice.repo.object_format();
        let sig = alice_identity
            .revision(&child_a)
            .unwrap()
            .sign(&alice.signer, format)
            .unwrap();
        alice_identity
            .transaction("Accept child_a", |tx, _| tx.accept(child_a, sig))
            .unwrap();

        let alice_did: Did = alice.signer.public_key().into();

        // Alice's accept on child_a should be skipped because she already
        // has an accept on the Active sibling child_b.
        assert!(
            !alice_identity
                .revision(&child_a)
                .unwrap()
                .accepted()
                .any(|did| did == alice_did),
            "Alice's accept on child_a should have been skipped (she already accepted sibling child_b)"
        );
    }

    /// When replaying an old history where a delegate created two sibling
    /// revisions, the second revision's implicit author accept is stripped.
    #[test]
    fn evaluation_strips_author_accept_for_sibling_creation() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice proposes first child (gets implicit accept).
        let mut doc1 = alice_identity.doc().clone().edit();
        doc1.visibility = Visibility::private([]);
        let child1 = alice_identity
            .update(
                cob::Title::new("Child 1").unwrap(),
                "",
                &doc1.clone().verified().unwrap(),
            )
            .unwrap();

        // Alice proposes second child via transaction (simulating old history).
        let mut doc2 = doc1.clone();
        doc2.visibility = Visibility::private([alice.signer.public_key().into()]);
        let current = alice_identity.current;
        let child2 = alice_identity
            .transaction("Child 2", |tx, repo| {
                *tx = Transaction::new_revision(
                    cob::Title::new("Child 2").unwrap(),
                    "",
                    &doc2.verified().unwrap(),
                    Some(current),
                    repo,
                    &alice.signer,
                )?;
                Ok(())
            })
            .unwrap();

        let alice_did: Did = alice.signer.public_key().into();

        // child1 has Alice's accept (she was the first to propose under this parent).
        assert!(
            alice_identity
                .revision(&child1)
                .unwrap()
                .accepted()
                .any(|did| did == alice_did),
            "child1 should have Alice's accept"
        );
        // child2's implicit accept was stripped because Alice already accepted child1.
        assert!(
            !alice_identity
                .revision(&child2)
                .unwrap()
                .accepted()
                .any(|did| did == alice_did),
            "child2 should NOT have Alice's accept"
        );
        // child2 still exists and is Active (just has 0 accept votes).
        assert_eq!(
            alice_identity.revision(&child2).unwrap().state,
            State::Active
        );
    }

    /// The `accept()` API rejects an accept if the delegate already
    /// accepted an Active sibling.
    #[test]
    fn accept_rejects_sibling_accept() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;
        let eve = &network.eve;
        let dave = &network.dave;

        // 4 delegates, majority = 3. This ensures Alice's accept of child_a
        // doesn't immediately adopt it (Bob + Alice = 2 < 3).
        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        alice_doc.delegate(eve.signer.public_key().into());
        alice_doc.delegate(dave.signer.public_key().into());
        let _a0 = alice_identity
            .update(
                cob::Title::new("Add delegates").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Bob proposes child_a.
        bob.repo.fetch(alice);
        let mut bob_identity = Identity::load_mut(&*bob.repo, &bob.signer).unwrap();
        let mut bob_doc = bob_identity.doc().clone().edit();
        bob_doc.visibility = Visibility::private([]);
        let child_a = bob_identity
            .update(
                cob::Title::new("Child A").unwrap(),
                "",
                &bob_doc.verified().unwrap(),
            )
            .unwrap();

        // Eve proposes child_b (sibling of child_a).
        eve.repo.fetch(alice);
        let mut eve_identity = Identity::load_mut(&*eve.repo, &eve.signer).unwrap();
        let mut eve_doc = eve_identity.doc().clone().edit();
        eve_doc.visibility = Visibility::private([eve.signer.public_key().into()]);
        let child_b = eve_identity
            .update(
                cob::Title::new("Child B").unwrap(),
                "",
                &eve_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice fetches both and accepts child_a.
        // child_a stays Active (Bob + Alice = 2/3, needs 3).
        alice.repo.fetch(bob);
        alice.repo.fetch(eve);
        alice_identity.reload().unwrap();
        alice_identity.accept(&child_a).unwrap();
        assert_eq!(
            alice_identity.revision(&child_a).unwrap().state,
            State::Active
        );

        // Alice tries to accept child_b — should fail.
        let err = alice_identity.accept(&child_b).unwrap_err();
        assert!(
            std::iter::successors(Some(&err as &dyn std::error::Error), |e| e.source())
                .filter_map(|e| e.downcast_ref::<ApplyError>())
                .any(|e| matches!(e, ApplyError::SiblingAccepted { .. })),
            "Expected SiblingAccepted error, got: {err:?}"
        );
    }

    /// The `update()` API rejects a second proposal if the delegate already
    /// has an accept on an Active sibling (child of current).
    #[test]
    fn update_rejects_second_sibling_proposal() {
        let network = Network::default();
        let alice = &network.alice;
        let bob = &network.bob;

        let mut alice_identity = Identity::load_mut(&*alice.repo, &alice.signer).unwrap();
        let mut alice_doc = alice_identity.doc().clone().edit();
        alice_doc.delegate(bob.signer.public_key().into());
        let _a1 = alice_identity
            .update(
                cob::Title::new("Add Bob").unwrap(),
                "",
                &alice_doc.verified().unwrap(),
            )
            .unwrap();

        // Alice proposes first child.
        let mut doc1 = alice_identity.doc().clone().edit();
        doc1.visibility = Visibility::private([]);
        let _child1 = alice_identity
            .update(
                cob::Title::new("Child 1").unwrap(),
                "",
                &doc1.verified().unwrap(),
            )
            .unwrap();

        // Alice tries to propose a second child (sibling) — should fail.
        let mut doc2 = alice_identity.doc().clone().edit();
        doc2.visibility = Visibility::private([alice.signer.public_key().into()]);
        let err = alice_identity
            .update(
                cob::Title::new("Child 2").unwrap(),
                "",
                &doc2.verified().unwrap(),
            )
            .unwrap_err();

        assert!(
            std::iter::successors(Some(&err as &dyn std::error::Error), |e| e.source())
                .filter_map(|e| e.downcast_ref::<ApplyError>())
                .any(|e| matches!(e, ApplyError::SiblingAccepted { .. })),
            "Expected SiblingAccepted error, got: {err:?}"
        );
    }
}
