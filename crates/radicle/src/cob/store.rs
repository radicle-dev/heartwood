//! Generic COB storage.
use std::fmt::Debug;
use std::marker::PhantomData;

use nonempty::NonEmpty;
use radicle_cob::Loaded;
use radicle_oid::ObjectFormat;
use serde::{Deserialize, Serialize};

use crate::cob::op::Op;
use crate::cob::{Create, Embed, EntryId, ObjectId, TypeName, Update, Updated, Uri, Version};
use crate::git;
use crate::prelude::*;
use crate::storage::git as storage;
use crate::storage::{HasRepoId, SignRepository};
use crate::{cob, identity};

pub mod access;
use access::WriteAs;

pub trait CobAction {
    /// Parent objects this action depends on. For example, patch revisions
    /// have the commit objects as their parent.
    fn parents(&self) -> Vec<git::Oid> {
        Vec::new()
    }

    fn try_for_each_oid<E>(&self, check: impl Fn(&git::Oid) -> Result<(), E>) -> Result<(), E>
    where
        Self: Sized,
    {
        self.parents().iter().try_for_each(check)
    }

    /// The outcome of some actions are to be referred later.
    /// For example, one action may create a comment, followed by another
    /// action that may create a reply to the comment, referring to it.
    /// Since actions are stored as part of [`crate::cob::op::Op`],
    /// and operations are the smallest identifiable units,
    /// this may lead to ambiguity.
    /// It would not be possible to to, say, address one particular comment out
    /// of two, if the corresponding actions of creations were part of the
    /// same operation.
    /// To help avoid this, implementations signal whether specific actions
    /// require "their own" identifier.
    /// This allows checking for multiple such actions before creating an
    /// operation.
    fn produces_identifier(&self) -> bool {
        false
    }
}

/// A collaborative object. Can be materialized from an operation history.
pub trait Cob: Sized {
    /// State shared by operations evaluated together.
    type Context: Default;
    /// The underlying action composing each operation.
    type Action: CobAction + for<'de> Deserialize<'de> + Serialize;
    /// Error returned by `apply` function.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Initialize an object with a fresh evaluation context.
    fn from_root<R: ReadRepository>(op: Op<Self::Action>, repo: &R) -> Result<Self, Self::Error> {
        Self::from_root_in(op, repo, &mut Self::Context::default())
    }

    /// Initialize an object in the context shared by a replay or batch.
    fn from_root_in<R: ReadRepository>(
        op: Op<Self::Action>,
        repo: &R,
        context: &mut Self::Context,
    ) -> Result<Self, Self::Error>;

    /// Apply a single operation with a fresh evaluation context.
    fn op<'a, R: ReadRepository, I: IntoIterator<Item = &'a cob::Entry>>(
        &mut self,
        op: Op<Self::Action>,
        concurrent: I,
        repo: &R,
    ) -> Result<(), Self::Error> {
        self.op_in(op, concurrent, repo, &mut Self::Context::default())
    }

    /// Apply an operation in the context shared by a replay or batch.
    fn op_in<'a, R: ReadRepository, I: IntoIterator<Item = &'a cob::Entry>>(
        &mut self,
        op: Op<Self::Action>,
        concurrent: I,
        repo: &R,
        context: &mut Self::Context,
    ) -> Result<(), <Self as Cob>::Error>;

    #[cfg(test)]
    /// Create an object from a history.
    fn from_history<R: ReadRepository>(
        history: &crate::cob::History,
        repo: &R,
    ) -> Result<Self, test::HistoryError<Self>>
    where
        Self: CobWithType,
    {
        test::from_history::<R, Self>(history, repo)
    }

    #[cfg(test)]
    /// Create an object from individual operations.
    /// Returns an error if any of the operations fails to apply.
    fn from_ops<R: ReadRepository>(
        ops: impl IntoIterator<Item = Op<Self::Action>>,
        repo: &R,
    ) -> Result<Self, Self::Error> {
        let mut ops = ops.into_iter();
        let Some(init) = ops.next() else {
            panic!("FromHistory::from_ops: operations list is empty");
        };
        let mut context = Self::Context::default();
        let mut state = Self::from_root_in(init, repo, &mut context)?;
        for op in ops {
            state.op_in(op, [], repo, &mut context)?;
        }
        Ok(state)
    }
}

/// Implementations are statically associated with a particular
/// type name of a collaborative object.
///
/// In most cases, this trait should be used in tandem with [`Cob`].
pub trait CobWithType {
    /// The type name of the collaborative object type which backs this implementation.
    fn type_name() -> &'static TypeName;
}

/// Store error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("create error: {0}")]
    Create(#[from] cob::error::Create),
    #[error("update error: {0}")]
    Update(#[from] cob::error::Update),
    #[error("retrieve error: {0}")]
    Retrieve(#[from] cob::error::Retrieve),
    #[error("remove error: {0}")]
    Remove(#[from] cob::error::Remove),
    #[error("cannot delete {0}: removing your ref would make operations unreachable")]
    RequiredRef(ObjectId),
    #[error(transparent)]
    Identity(#[from] identity::doc::DocError),
    #[error(transparent)]
    Serialize(#[from] serde_json::Error),
    #[error("object `{1}` of type `{0}` was not found")]
    NotFound(TypeName, ObjectId),
    #[error("cannot load {0}")]
    PrunedRoot(#[from] cob::error::PrunedRoot),
    #[error("signed refs: {0}")]
    SignRefs(Box<storage::RepositoryError>),
    #[error("invalid or unknown embed URI: {0}")]
    EmbedUri(Uri),
    #[error(transparent)]
    Git(git::raw::Error),
    #[error("failed to find reference '{name}': {err}")]
    RefLookup {
        name: git::fmt::RefString,
        #[source]
        err: git::raw::Error,
    },
    #[error(
        "transaction already contains action {0} which produces an identifier, denying to add action {1} which also produces an identifier"
    )]
    ClashingIdentifiers(String, String),
}

/// The [`Scope`] of a [`Store`] keeps track of what collaborative object is
/// being accessed.
///
/// For example, a `Scope<Patch>` keeps track of `Patch` access.
///
/// The type parameter `T` is the collaborative object type.
pub struct Scope<'a, T> {
    witness: PhantomData<T>,
    type_name: &'a TypeName,
}

impl<'a, T: CobWithType> Scope<'a, T> {
    fn new() -> Self {
        Self {
            witness: PhantomData,
            type_name: T::type_name(),
        }
    }
}

/// Storage for collaborative objects of a specific type `T` in a single repository.
pub struct Store<'a, T, Repo, Access> {
    identity: Option<git::Oid>,
    repo: &'a Repo,
    scope: Scope<'a, T>,
    access: Access,
}

impl<T, Repo, Access> HasRepoId for Store<'_, T, Repo, Access>
where
    Repo: HasRepoId,
{
    fn rid(&self) -> RepoId {
        self.repo.rid()
    }
}

impl<T, Repo, Access> AsRef<Repo> for Store<'_, T, Repo, Access> {
    fn as_ref(&self) -> &Repo {
        self.repo
    }
}

impl<'a, T, Repo, Access> Store<'a, T, Repo, Access>
where
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
    Access: access::Access,
{
    pub fn open_for(
        type_name: &'a TypeName,
        repo: &'a Repo,
        access: Access,
    ) -> Result<Self, Error> {
        Ok(Self {
            repo,
            identity: None,
            scope: Scope {
                witness: PhantomData,
                type_name,
            },
            access,
        })
    }
}

impl<'a, T, Repo, Access> Store<'a, T, Repo, Access>
where
    Repo: ReadRepository,
{
    /// Return the object format of the underlying repository.
    pub fn object_format(&self) -> ObjectFormat {
        self.repo.object_format()
    }
}

impl<'a, T, Repo, Access> Store<'a, T, Repo, Access>
where
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
    Access: access::Access,
{
    /// Return a new store with the attached identity.
    pub fn identity(self, identity: git::Oid) -> Self {
        Self {
            repo: self.repo,
            identity: Some(identity),
            scope: self.scope,
            access: self.access,
        }
    }
}

impl<'a, T, Repo, Access> Store<'a, T, Repo, Access>
where
    T: CobWithType,
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
    Access: access::Access,
{
    /// Open a new generic store.
    pub fn open(repo: &'a Repo, access: Access) -> Result<Self, Error> {
        Ok(Self {
            repo,
            identity: None,
            scope: Scope::new(),
            access,
        })
    }
}

impl<'a, 'b, T, Repo, Signer: crypto::Signer> Store<'a, T, Repo, WriteAs<'b, Signer>>
where
    T: Cob + cob::Evaluate<Repo>,
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
{
    #[deprecated(note = "only exists to accommodate signatures in crate::cob::identity")]
    pub(super) fn signer(&self) -> &Signer {
        self.access.signer
    }

    #[deprecated(note = "only exists to accommodate signatures in crate::cob::identity")]
    pub(super) fn repo(&self) -> &Repo {
        self.repo
    }

    #[must_use]
    pub fn transaction(
        &self,
        actions: Vec<T::Action>,
        embeds: Vec<Embed<Uri>>,
    ) -> Transaction<T, Repo> {
        Transaction::new(self.scope.type_name.clone(), actions, embeds)
    }
}

impl<'a, 'b, T, Repo, Signer> Store<'a, T, Repo, WriteAs<'b, Signer>>
where
    T: Cob + cob::Evaluate<Repo>,
    T::Action: Serialize,
    Repo: ReadRepository + SignRepository + cob::Store<Namespace = NodeId>,
    Signer: crypto::Signer,
{
    /// Update an object.
    pub fn update(
        &mut self,
        type_name: &TypeName,
        object_id: ObjectId,
        message: &str,
        actions: impl Into<NonEmpty<T::Action>>,
        embeds: Vec<Embed<Uri>>,
    ) -> Result<Updated<T>, Error> {
        let actions = actions.into();
        let related = actions.iter().flat_map(T::Action::parents).collect();
        let changes = actions.try_map(encoding::encode)?;
        let embeds = embeds
            .into_iter()
            .map(|e| {
                Ok::<_, Error>(Embed {
                    content: git::Oid::try_from(&e.content).map_err(Error::EmbedUri)?,
                    name: e.name.clone(),
                })
            })
            .collect::<Result<_, _>>()?;
        let namespace = self.access.signer.public_key();
        let updated = cob::update(
            self.repo,
            self.access.signer,
            self.identity,
            related,
            namespace,
            Update {
                object_id,
                type_name: type_name.clone(),
                message: message.to_owned(),
                embeds,
                changes,
            },
        )?;
        self.repo
            .sign_refs(self.access.signer)
            .map_err(|e| Error::SignRefs(Box::new(e)))?;

        Ok(updated)
    }

    /// Create an object.
    pub fn create(
        &mut self,
        message: &str,
        actions: impl Into<NonEmpty<T::Action>>,
        embeds: Vec<Embed<Uri>>,
    ) -> Result<(ObjectId, T), Error> {
        let actions = actions.into();
        let parents = actions.iter().flat_map(T::Action::parents).collect();
        let contents = actions.try_map(encoding::encode)?;
        let embeds = embeds
            .into_iter()
            .map(|e| {
                Ok::<_, Error>(Embed {
                    content: git::Oid::try_from(&e.content).map_err(Error::EmbedUri)?,
                    name: e.name.clone(),
                })
            })
            .collect::<Result<_, _>>()?;
        let namespace = self.access.signer.public_key();
        let cob = cob::create::<T, _>(
            self.repo,
            self.access.signer,
            self.identity,
            parents,
            namespace,
            Create {
                type_name: self.scope.type_name.clone(),
                version: Version::default(),
                message: message.to_owned(),
                embeds,
                contents,
            },
        )?;
        // Nb. We can't sign our refs before the identity refs exist, which are created after
        // the identity COB is created. Therefore we manually sign refs when creating identity
        // COBs.
        if self.scope.type_name != &*crate::cob::identity::TYPENAME {
            self.repo
                .sign_refs(self.access.signer)
                .map_err(|e| Error::SignRefs(Box::new(e)))?;
        }
        Ok((*cob.id(), cob.object))
    }

    /// Remove our COB ref unless another COB ref needs it for reachability.
    pub fn remove(&mut self, id: &ObjectId) -> Result<(), Error> {
        let namespace = self.access.signer.public_key();
        let type_name = self.scope.type_name;
        let name = git::refs::storage::cob_with_namespace(namespace, type_name, id);
        let lookup = |name: &git::fmt::Namespaced| {
            let reference = name.strip_namespace();
            match self.repo.reference_oid(namespace, &reference) {
                Ok(tip) => Ok(Some(tip)),
                Err(err) if err.code() == git::raw::ErrorCode::NotFound => Ok(None),
                Err(err) => Err(Error::RefLookup {
                    name: name.to_ref_string(),
                    err,
                }),
            }
        };
        if lookup(&name)?.is_none() {
            return Ok(());
        }

        // Our ref can establish reachability, but only surviving tips need it.
        let refs = self
            .repo
            .objects(type_name, id)
            .map_err(|err| cob::error::Retrieve::Refs { err: Box::new(err) })?;
        let draft = git::refs::storage::draft::cob(namespace, type_name, id);
        let tips = refs
            .iter()
            .filter(|r| r.name.as_str() != name.as_str())
            .map(|r| r.target.id)
            .chain(lookup(&draft)?)
            .collect::<Vec<_>>();
        if cob::object::info::required_authors(self.repo, type_name, id, &refs, &tips)
            .contains(namespace)
        {
            return Err(Error::RequiredRef(*id));
        }

        cob::remove(self.repo, namespace, type_name, id)?;
        self.repo
            .sign_refs(self.access.signer)
            .map_err(|e| Error::SignRefs(Box::new(e)))?;
        Ok(())
    }
}

impl<'a, T, Repo, Access> Store<'a, T, Repo, Access>
where
    T: Cob + cob::Evaluate<Repo> + 'a,
    T::Action: Serialize,
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
    Access: access::Access,
{
    /// Get an object.
    pub fn get(&self, id: &ObjectId) -> Result<Option<T>, Error> {
        Ok(self.get_with_reachability(id)?.object)
    }

    /// Get an object and the authors with unreachable changes in its history.
    /// The authors are reported even if pruning left no object.
    pub fn get_with_reachability(&self, id: &ObjectId) -> Result<Loaded<T>, Error> {
        self.get_with_reachability_in(id, &mut Default::default())
    }

    /// Reuse the evaluation context for multiple reads in one batch.
    pub fn get_with_reachability_in(
        &self,
        id: &ObjectId,
        context: &mut <T as cob::Evaluate<Repo>>::Context,
    ) -> Result<Loaded<T>, Error> {
        let raw =
            cob::get_with_reachability_in::<T, _>(self.repo, self.scope.type_name, id, context)?;
        Ok(raw.map(|cob| cob.object))
    }

    /// Return all objects.
    pub fn all(
        &self,
    ) -> Result<
        impl ExactSizeIterator<Item = Result<(ObjectId, T), Error>> + use<'a, T, Repo, Access>,
        Error,
    > {
        Ok(self
            .all_with_reachability()?
            .filter_map(|loaded| Some(Ok((loaded.id, loaded.object?))))
            .collect::<Vec<_>>()
            .into_iter())
    }

    /// Return all objects with the unreachable authors for each one. Objects
    /// whose root was pruned are returned without a value.
    pub fn all_with_reachability(
        &self,
    ) -> Result<impl ExactSizeIterator<Item = Loaded<T>> + use<'a, T, Repo, Access>, Error> {
        self.all_with_reachability_in(&mut Default::default())
    }

    /// Reuse the evaluation context across lists in one batch.
    pub fn all_with_reachability_in(
        &self,
        context: &mut <T as cob::Evaluate<Repo>>::Context,
    ) -> Result<impl ExactSizeIterator<Item = Loaded<T>> + use<'a, T, Repo, Access>, Error> {
        let raw = cob::list_with_reachability_in::<T, _>(self.repo, self.scope.type_name, context)?;
        Ok(raw.into_iter().map(|loaded| loaded.map(|cob| cob.object)))
    }

    /// Return true if the list of issues is empty.
    pub fn is_empty(&self) -> Result<bool, Error> {
        Ok(self.count()? == 0)
    }

    /// Return objects count.
    pub fn count(&self) -> Result<usize, Error> {
        let raw = cob::list::<T, _>(self.repo, self.scope.type_name)?;

        Ok(raw.len())
    }
}

/// Allows operations to be batched atomically.
#[derive(Debug)]
pub struct Transaction<T: Cob + cob::Evaluate<R>, R> {
    actions: Vec<T::Action>,
    embeds: Vec<Embed<Uri>>,

    // Internal state kept for validation of the transaction.
    // If an action that produces an identifier is added to
    // the transaction, then this will track its index,
    // so that adding a second action that produces an identifier
    // can fail with a useful error.
    produces_identifier: Option<usize>,

    repo: PhantomData<R>,
    type_name: TypeName,
}

impl<T: Cob + CobWithType + cob::Evaluate<R>, R> Default for Transaction<T, R> {
    fn default() -> Self {
        Self {
            actions: Vec::new(),
            embeds: Vec::new(),
            produces_identifier: None,
            repo: PhantomData,
            type_name: T::type_name().clone(),
        }
    }
}

impl<T, R> Transaction<T, R>
where
    T: Cob + cob::Evaluate<R>,
{
    #[must_use]
    pub fn new(type_name: TypeName, actions: Vec<T::Action>, embeds: Vec<Embed<Uri>>) -> Self {
        Self {
            actions,
            embeds,
            produces_identifier: None,
            repo: PhantomData,
            type_name,
        }
    }

    #[deprecated(note = "only exists to accommodate signatures in crate::cob::identity")]
    pub(super) fn into_inner(self) -> (Vec<T::Action>, Vec<Embed<Uri>>) {
        (self.actions, self.embeds)
    }
}

impl<T, Repo> Transaction<T, Repo>
where
    T: Cob + CobWithType + cob::Evaluate<Repo>,
{
    /// Create a new transaction to be used as the initial set of operations for a COB.
    pub fn initial<'a, 'b, Tx, F>(
        message: &str,
        store: &mut Store<'a, T, Repo, WriteAs<'b, impl crypto::Signer>>,
        operations: F,
    ) -> Result<(ObjectId, T), Error>
    where
        T::Action: Serialize + Clone,
        Repo: ReadRepository + SignRepository + cob::Store<Namespace = NodeId>,
        Tx: From<Self>,
        Self: From<Tx>,
        F: FnOnce(&mut Tx, &Repo) -> Result<(), Error>,
    {
        let mut tx = Tx::from(Transaction::default());
        operations(&mut tx, store.as_ref())?;
        let tx = Self::from(tx);

        let actions = NonEmpty::from_vec(tx.actions)
            .expect("Transaction::initial: transaction must contain at least one action");

        store.create(message, actions, tx.embeds)
    }
}

impl<T, Repo> Transaction<T, Repo>
where
    T: Cob + cob::Evaluate<Repo>,
{
    /// Add an action to this transaction.
    pub fn push(&mut self, action: T::Action) -> Result<(), Error> {
        if action.produces_identifier() {
            if let Some(index) = self.produces_identifier {
                return Err(Error::ClashingIdentifiers(
                    serde_json::to_string(
                        self.actions
                            .get(index)
                            .expect("identifier index points to a previous action"),
                    )?,
                    serde_json::to_string(&action)?,
                ));
            } else {
                self.produces_identifier = Some(self.actions.len())
            }
        }

        self.actions.push(action);

        Ok(())
    }

    /// Add actions to this transaction.
    /// Note that we cannot implement [`std::iter::Extend`] because [`Self::push`]
    /// validates the action being pushed, and therefore is fallible.
    pub fn extend<I: IntoIterator<Item = T::Action>>(&mut self, actions: I) -> Result<(), Error> {
        for action in actions {
            self.push(action)?;
        }
        Ok(())
    }

    /// Embed media into the transaction.
    pub fn embed(&mut self, embeds: impl IntoIterator<Item = Embed<Uri>>) -> Result<(), Error> {
        self.embeds.extend(embeds);

        Ok(())
    }

    /// Commit transaction.
    ///
    /// Returns an operation that can be applied onto an in-memory state.
    pub fn commit<'a>(
        self,
        msg: &str,
        id: ObjectId,
        store: &mut Store<T, Repo, WriteAs<'a, impl crypto::Signer>>,
    ) -> Result<(T, EntryId), Error>
    where
        T::Action: Serialize + Clone,
        Repo: ReadRepository + SignRepository + cob::Store<Namespace = NodeId>,
    {
        let updated = self.commit_with_reachability(msg, id, store)?;
        Ok((updated.object.object, updated.head))
    }

    /// Keep the evaluation result for write-through caches.
    pub(super) fn commit_with_reachability<'a>(
        self,
        msg: &str,
        id: ObjectId,
        store: &mut Store<T, Repo, WriteAs<'a, impl crypto::Signer>>,
    ) -> Result<Updated<T>, Error>
    where
        T::Action: Serialize + Clone,
        Repo: ReadRepository + SignRepository + cob::Store<Namespace = NodeId>,
    {
        let actions = NonEmpty::from_vec(self.actions)
            .expect("Transaction::commit: transaction must not be empty");

        store.update(&self.type_name, id, msg, actions, self.embeds)
    }
}

/// Get an object's operations without decoding them.
pub fn ops<R: cob::Store>(
    id: &ObjectId,
    type_name: &TypeName,
    repo: &R,
) -> Result<NonEmpty<Op<Vec<u8>>>, Error> {
    let cob = cob::get::<NonEmpty<cob::Entry>, _>(repo, type_name, id)?;

    if let Some(cob) = cob {
        Ok(cob.object.map(Op::from))
    } else {
        Err(Error::NotFound(type_name.clone(), *id))
    }
}

pub mod encoding {
    use serde::Serialize;

    use crate::canonical::formatter::CanonicalFormatter;

    /// Serialize the change into a byte string.
    pub fn encode<A: Serialize>(action: A) -> Result<Vec<u8>, serde_json::Error> {
        let mut buf = Vec::new();
        let mut serializer =
            serde_json::Serializer::with_formatter(&mut buf, CanonicalFormatter::new());

        action.serialize(&mut serializer)?;

        Ok(buf)
    }
}

#[cfg(test)]
pub mod test {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn issues_and_patches_share_one_identity_lookup_per_batch() {
        use crate::cob::{Title, issue, patch};
        use crate::test::setup::NodeWithRepo;

        let alice = NodeWithRepo::default();
        let repo = &*alice.repo;
        let branch = alice.repo.checkout().branch_with([("README", b"Fix")]);
        let mut issues = issue::Cache::no_cache(repo, &alice.signer).unwrap();
        let issue = *issues
            .create(Title::new("Bug").unwrap(), "Details", &[], &[], [])
            .unwrap()
            .id();
        let mut patches = patch::Cache::no_cache(repo, &alice.signer).unwrap();
        let patch = *patches
            .create(
                Title::new("Fix").unwrap(),
                "Details",
                patch::MergeTarget::Delegates,
                branch.base,
                branch.oid,
                &[],
            )
            .unwrap()
            .id();

        let issues = issue::Issues::open(repo, access::ReadOnly).unwrap();
        let patches = patch::Patches::open(repo, access::ReadOnly).unwrap();
        let mut context = Default::default();
        assert!(
            issues
                .get_with_reachability_in(&issue, &mut context)
                .unwrap()
                .object
                .is_some()
        );

        // Make an independent identity lookup fail for the rest of the batch.
        repo.raw()
            .find_reference("refs/rad/id")
            .unwrap()
            .delete()
            .unwrap();
        let mut listed = patches.all_with_reachability_in(&mut context).unwrap();
        assert_eq!(listed.next().unwrap().id, patch);
        assert!(
            patches
                .get_with_reachability_in(&patch, &mut context)
                .unwrap()
                .object
                .is_some()
        );
        assert!(patches.get(&patch).is_err());
    }

    #[derive(Debug, thiserror::Error)]
    pub enum HistoryError<T: Cob> {
        #[error("apply: {0}")]
        Apply(T::Error),
        #[error("operation decoding failed: {0}")]
        Op(#[from] cob::op::OpEncodingError),
    }

    /// Turn a history into a concrete type, by traversing the history and applying each operation
    /// to the state, skipping branches that return errors.
    pub fn from_history<R: ReadRepository, T: Cob + CobWithType>(
        history: &crate::cob::History,
        repo: &R,
    ) -> Result<T, HistoryError<T>> {
        use std::ops::ControlFlow;

        let root = history.root();
        let address = cob::Address::new(repo.id(), T::type_name(), root.id());
        let children = history.children_of(root.id());
        let op = Op::try_from(root)?;
        let mut context = T::Context::default();
        let initial = T::from_root_in(op, repo, &mut context).map_err(HistoryError::Apply)?;
        let obj = history.traverse(initial, &children, |mut acc, _, entry| {
            match Op::try_from(entry) {
                Ok(op) => {
                    if let Err(err) = acc.op_in(op, [], repo, &mut context) {
                        log::warn!("{address}: Error applying op: {err}");
                        return ControlFlow::Break(acc);
                    }
                }
                Err(err) => {
                    log::warn!("{address}: Error decoding ops: {err}");
                    return ControlFlow::Break(acc);
                }
            }
            ControlFlow::Continue(acc)
        });

        Ok(obj)
    }
}
