pub mod cache;

use std::collections::BTreeSet;
use std::ops::Deref;
use std::str::FromStr;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cob;
use crate::cob::common::{Author, Authorization, Label, Reaction, Timestamp, Uri};
use crate::cob::store::Transaction;
use crate::cob::store::access::WriteAs;
use crate::cob::store::{Cob, CobAction};
use crate::cob::thread::{Comment, CommentId, Thread};
use crate::cob::{ActorId, Embed, EntryId, ObjectId, TypeName, op, store};
use crate::cob::{TitleError, thread};
use crate::git;
use crate::node::NodeId;
use crate::prelude::{Did, Doc, ReadRepository, RepoId};
use crate::storage;
use crate::storage::{HasRepoId, IdentityDocError, RepositoryError, WriteRepository};

pub use cache::Cache;

/// Issue operation.
pub type Op = cob::Op<Action>;

/// Type name of an issue.
pub static TYPENAME: LazyLock<TypeName> =
    LazyLock::new(|| FromStr::from_str("xyz.radicle.issue").expect("type name is valid"));

/// Identifier for an issue.
pub type IssueId = ObjectId;

pub type IssueStream<'a> = cob::stream::Stream<'a, Action>;

impl<'a> IssueStream<'a> {
    pub fn init(issue: IssueId, store: &'a storage::git::Repository) -> Self {
        let history = cob::stream::CobRange::new(&TYPENAME, &issue);
        Self::new(&store.backend, history, TYPENAME.clone())
    }
}

/// Error updating or creating issues.
#[derive(Error, Debug)]
pub enum Error {
    #[error(transparent)]
    ObjectFormat(#[from] op::ObjectFormatMismatch),
    /// Error loading the identity document.
    #[error("identity doc failed to load: {0}")]
    Doc(#[from] IdentityDocError),
    #[error("thread apply failed: {0}")]
    Thread(#[from] thread::Error),
    #[error("store: {0}")]
    Store(#[from] store::Error),
    #[error("invalid issue title due to: {0}")]
    TitleError(#[from] TitleError),
    /// Action not authorized.
    #[error("{0} not authorized to apply {1:?}")]
    NotAuthorized(ActorId, Action),
    /// Action not allowed.
    #[error("action is not allowed: {0}")]
    NotAllowed(EntryId),
    /// Title is invalid.
    #[error("invalid title: {0:?}")]
    InvalidTitle(String),
    /// The identity doc is missing.
    #[error("identity document missing")]
    MissingIdentity,
    /// General error initializing an issue.
    #[error("initialization failed: {0}")]
    Init(&'static str),
    /// Error decoding an operation.
    #[error("op decoding failed: {0}")]
    Op(#[from] op::OpEncodingError),
    #[error("failed to update issue {id} in cache: {err}")]
    CacheUpdate {
        id: IssueId,
        #[source]
        err: Box<dyn std::error::Error + Send + Sync + 'static>,
    },
    #[error("failed to remove issue {id} from cache : {err}")]
    CacheRemove {
        id: IssueId,
        #[source]
        err: Box<dyn std::error::Error + Send + Sync + 'static>,
    },
    #[error("failed to cache issues: {0}")]
    CacheWriteAll(#[from] cob::cache::Error),
}

/// Reason why an issue was closed.
#[derive(Debug, Clone, Copy, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloseReason {
    Other,
    Solved,
}

impl std::fmt::Display for CloseReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let reason = match self {
            Self::Other => "unspecified",
            Self::Solved => "solved",
        };
        write!(f, "{reason}")
    }
}

/// Issue state.
#[derive(Debug, Default, Clone, Copy, PartialOrd, Ord, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum State {
    /// The issue is closed.
    Closed { reason: CloseReason },
    /// The issue is open.
    #[default]
    Open,
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed { .. } => write!(f, "closed"),
            Self::Open => write!(f, "open"),
        }
    }
}

impl State {
    #[must_use]
    pub fn lifecycle_message(self) -> String {
        match self {
            Self::Open => "Open issue".to_owned(),
            Self::Closed { .. } => "Close issue".to_owned(),
        }
    }
}

/// Issue state. Accumulates [`Action`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// Actors assigned to this issue.
    pub(super) assignees: BTreeSet<Did>,
    /// Title of the issue.
    pub(super) title: String,
    /// Current state of the issue.
    pub(super) state: State,
    /// Associated labels.
    pub(super) labels: BTreeSet<Label>,
    /// Discussion around this issue.
    pub(super) thread: Thread,
}

impl cob::store::CobWithType for Issue {
    fn type_name() -> &'static TypeName {
        &TYPENAME
    }
}

impl store::Cob for Issue {
    type Action = Action;
    type Error = Error;

    fn from_root<R: ReadRepository>(op: Op, repo: &R) -> Result<Self, Self::Error> {
        op.validate_object_format(repo.object_format())?;
        let doc = op.identity_doc(repo)?.ok_or(Error::MissingIdentity)?;
        let mut actions = op.actions.into_iter();
        let Some(Action::Comment {
            body,
            reply_to: None,
            embeds,
        }) = actions.next()
        else {
            return Err(Error::Init("the first action must be of type `comment`"));
        };
        let comment = Comment::new(op.author, body, None, None, embeds, op.timestamp);
        let thread = Thread::new(op.id, comment);
        let mut issue = Issue::new(thread);

        for action in actions {
            match issue.authorization(&action, &op.author, &doc)? {
                Authorization::Allow => {
                    issue.action(action, op.id, op.author, op.timestamp, &[], &doc, repo)?;
                }
                Authorization::Deny => {
                    return Err(Error::NotAuthorized(op.author, action));
                }
                Authorization::Unknown => {
                    // Note that this shouldn't really happen since there's no concurrency in the
                    // root operation.
                    continue;
                }
            }
        }
        Ok(issue)
    }

    fn op<'a, R: ReadRepository, I: IntoIterator<Item = &'a cob::Entry>>(
        &mut self,
        op: Op,
        concurrent: I,
        repo: &R,
    ) -> Result<(), Error> {
        op.validate_object_format(repo.object_format())?;
        let doc = op.identity_doc(repo)?.ok_or(Error::MissingIdentity)?;
        let concurrent = concurrent.into_iter().collect::<Vec<_>>();

        for action in op.actions {
            log::trace!(target: "issue", "Applying {} {action:?}", op.id);

            if let Err(e) = self.op_action(
                action,
                op.id,
                op.author,
                op.timestamp,
                &concurrent,
                &doc,
                repo,
            ) {
                log::error!(target: "issue", "Error applying {}: {e}", op.id);
                return Err(e);
            }
        }
        Ok(())
    }
}

impl<R: ReadRepository> cob::Evaluate<R> for Issue {
    type Error = Error;

    fn init(entry: &cob::Entry, repo: &R) -> Result<Self, Self::Error> {
        let op = Op::try_from(entry)?;
        let object = Issue::from_root(op, repo)?;

        Ok(object)
    }

    fn apply<'a, I: Iterator<Item = (&'a EntryId, &'a cob::Entry)>>(
        &mut self,
        entry: &cob::Entry,
        concurrent: I,
        repo: &R,
    ) -> Result<(), Self::Error> {
        let op = Op::try_from(entry)?;

        self.op(op, concurrent.map(|(_, e)| e), repo)
    }
}

impl Issue {
    /// Construct a new issue.
    #[must_use]
    pub fn new(thread: Thread) -> Self {
        Self {
            assignees: BTreeSet::default(),
            title: String::default(),
            state: State::default(),
            labels: BTreeSet::default(),
            thread,
        }
    }

    pub fn assignees(&self) -> impl Iterator<Item = &Did> + '_ {
        self.assignees.iter()
    }

    #[must_use]
    pub fn title(&self) -> &str {
        self.title.as_str()
    }

    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn labels(&self) -> impl Iterator<Item = &Label> {
        self.labels.iter()
    }

    #[must_use]
    pub fn timestamp(&self) -> Timestamp {
        self.thread
            .comments()
            .next()
            .map(|(_, c)| c)
            .expect("Issue::timestamp: at least one comment is present")
            .timestamp()
    }

    #[must_use]
    pub fn author(&self) -> Author {
        self.thread
            .comments()
            .next()
            .map(|(_, c)| Author::new(c.author()))
            .expect("Issue::author: at least one comment is present")
    }

    #[must_use]
    pub fn root(&self) -> (&CommentId, &Comment) {
        self.thread
            .comments()
            .next()
            .expect("Issue::root: at least one comment is present")
    }

    #[must_use]
    pub fn description(&self) -> &str {
        self.thread
            .comments()
            .next()
            .map(|(_, c)| c.body())
            .expect("Issue::description: at least one comment is present")
    }

    #[must_use]
    pub fn thread(&self) -> &Thread {
        &self.thread
    }

    pub fn comments(&self) -> impl Iterator<Item = (&CommentId, &thread::Comment)> {
        self.thread.comments()
    }

    /// Get replies to a specific comment.
    pub fn replies_to<'a>(
        &'a self,
        to: &'a CommentId,
    ) -> impl Iterator<Item = (&'a CommentId, &'a thread::Comment)> {
        self.thread.replies(to)
    }

    /// Iterate over all top-level replies. Does not include the top-level root comment.
    /// Use [`Issue::comments`] to get all comments including the "root" comment.
    pub fn replies(&self) -> impl Iterator<Item = (&CommentId, &thread::Comment)> {
        self.comments().skip(1)
    }

    /// Apply authorization rules on issue actions.
    pub fn authorization(
        &self,
        action: &Action,
        actor: &ActorId,
        doc: &Doc,
    ) -> Result<Authorization, Error> {
        if doc.is_delegate(&actor.into()) {
            // A delegate is authorized to do all actions.
            return Ok(Authorization::Allow);
        }
        let author: ActorId = *self.author().id().as_key();
        let outcome = match action {
            // Only delegate can assign someone to an issue.
            Action::Assign { assignees } => {
                if assignees == &self.assignees {
                    // No-op is allowed for backwards compatibility.
                    Authorization::Allow
                } else {
                    Authorization::Deny
                }
            }
            // Issue authors can edit their own issues.
            Action::Edit { .. } => Authorization::from(*actor == author),
            // Issue authors can close or re-open their own issue.
            Action::Lifecycle { state } => Authorization::from(match state {
                State::Closed { .. } => *actor == author,
                State::Open => *actor == author,
            }),
            // Only delegate can label an issue.
            Action::Label { labels } => {
                if labels == &self.labels {
                    // No-op is allowed for backwards compatibility.
                    Authorization::Allow
                } else {
                    Authorization::Deny
                }
            }
            // All roles can comment on an issues
            Action::Comment { .. } => Authorization::Allow,
            // All roles can edit or redact their own comments.
            Action::CommentEdit { id, .. } | Action::CommentRedact { id, .. } => {
                if let Some(comment) = self.thread.get_comment(id) {
                    if let Some(comment) = comment {
                        Authorization::from(actor == comment.author())
                    } else {
                        Authorization::Unknown
                    }
                } else {
                    return Err(Error::Thread(thread::Error::Missing(*id)));
                }
            }
            // All roles can react to a comment on an issue.
            Action::CommentReact { .. } => Authorization::Allow,
        };
        Ok(outcome)
    }
}

impl Issue {
    fn op_action<R: ReadRepository>(
        &mut self,
        action: Action,
        id: EntryId,
        author: ActorId,
        timestamp: Timestamp,
        concurrent: &[&cob::Entry],
        doc: &Doc,
        repo: &R,
    ) -> Result<(), Error> {
        match self.authorization(&action, &author, doc)? {
            Authorization::Allow => {
                self.action(action, id, author, timestamp, concurrent, doc, repo)
            }
            Authorization::Deny => Err(Error::NotAuthorized(author, action)),
            Authorization::Unknown => Ok(()),
        }
    }

    /// Apply a single action to the issue.
    fn action<R: ReadRepository>(
        &mut self,
        action: Action,
        entry: EntryId,
        author: ActorId,
        timestamp: Timestamp,
        _concurrent: &[&cob::Entry],
        _doc: &Doc,
        _repo: &R,
    ) -> Result<(), Error> {
        match action {
            Action::Assign { assignees } => {
                self.assignees = BTreeSet::from_iter(assignees);
            }
            Action::Edit { title } => {
                self.title = title.to_string();
            }
            Action::Lifecycle { state } => {
                self.state = state;
            }
            Action::Label { labels } => {
                self.labels = BTreeSet::from_iter(labels);
            }
            Action::Comment {
                body,
                reply_to,
                embeds,
            } => {
                thread::comment(
                    &mut self.thread,
                    entry,
                    author,
                    timestamp,
                    body,
                    reply_to,
                    None,
                    embeds,
                )?;
            }
            Action::CommentEdit { id, body, embeds } => {
                thread::edit(&mut self.thread, entry, author, id, timestamp, body, embeds)?;
            }
            Action::CommentRedact { id } => {
                let (root, _) = self.root();
                if id == *root {
                    return Err(Error::NotAllowed(entry));
                }
                thread::redact(&mut self.thread, entry, id)?;
            }
            Action::CommentReact {
                id,
                reaction,
                active,
            } => {
                thread::react(&mut self.thread, entry, author, id, reaction, active)?;
            }
        }
        Ok(())
    }
}

impl<'a, 'b, 'g, Repo, Signer: crypto::Signer, Cache>
    From<IssueMut<'a, 'b, 'g, Repo, Signer, Cache>> for (IssueId, Issue)
{
    fn from(value: IssueMut<'a, 'b, 'g, Repo, Signer, Cache>) -> Self {
        (value.id, value.issue)
    }
}

impl Deref for Issue {
    type Target = Thread;

    fn deref(&self) -> &Self::Target {
        &self.thread
    }
}

impl<R: ReadRepository> store::Transaction<Issue, R> {
    /// Assign DIDs to the issue.
    pub fn assign(&mut self, assignees: impl IntoIterator<Item = Did>) -> Result<(), store::Error> {
        self.push(Action::Assign {
            assignees: assignees.into_iter().collect(),
        })
    }

    /// Edit an issue comment.
    pub fn edit_comment(
        &mut self,
        id: CommentId,
        body: impl ToString,
        embeds: Vec<Embed<Uri>>,
    ) -> Result<(), store::Error> {
        self.embed(embeds.clone())?;
        self.push(Action::CommentEdit {
            id,
            body: body.to_string(),
            embeds,
        })
    }

    /// Set the issue title.
    pub fn edit(&mut self, title: cob::Title) -> Result<(), store::Error> {
        self.push(Action::Edit { title })
    }

    /// Redact a comment.
    pub fn redact_comment(&mut self, id: CommentId) -> Result<(), store::Error> {
        self.push(Action::CommentRedact { id })
    }

    /// Lifecycle an issue.
    pub fn lifecycle(&mut self, state: State) -> Result<(), store::Error> {
        self.push(Action::Lifecycle { state })
    }

    /// Comment on an issue.
    pub fn comment<S: ToString>(
        &mut self,
        body: S,
        reply_to: CommentId,
        embeds: Vec<Embed<Uri>>,
    ) -> Result<(), store::Error> {
        self.embed(embeds.clone())?;
        self.push(Action::Comment {
            body: body.to_string(),
            reply_to: Some(reply_to),
            embeds,
        })
    }

    /// Label an issue.
    pub fn label(&mut self, labels: impl IntoIterator<Item = Label>) -> Result<(), store::Error> {
        self.push(Action::Label {
            labels: labels.into_iter().collect(),
        })
    }

    /// React to an issue comment.
    pub fn react(
        &mut self,
        id: CommentId,
        reaction: Reaction,
        active: bool,
    ) -> Result<(), store::Error> {
        self.push(Action::CommentReact {
            id,
            reaction,
            active,
        })
    }

    ////////////////////////////////////////////////////////////////////////////////////////////////

    /// Create the issue thread.
    fn thread<S: ToString>(
        &mut self,
        body: S,
        embeds: impl IntoIterator<Item = Embed<Uri>>,
    ) -> Result<(), store::Error> {
        let embeds = embeds.into_iter().collect::<Vec<_>>();

        self.embed(embeds.clone())?;
        self.push(Action::Comment {
            body: body.to_string(),
            reply_to: None,
            embeds,
        })
    }
}

pub struct IssueMut<'a, 'b, 'g, Repo, Signer: crypto::Signer, Cache> {
    id: ObjectId,
    issue: Issue,
    store: &'g mut Issues<'a, Repo, WriteAs<'b, Signer>>,
    cache: &'g mut Cache,
}

impl<Repo, Signer: crypto::Signer, Cache> std::fmt::Debug
    for IssueMut<'_, '_, '_, Repo, Signer, Cache>
{
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("IssueMut")
            .field("id", &self.id)
            .field("issue", &self.issue)
            .finish()
    }
}

impl<Repo, Signer: crypto::Signer, Cache> IssueMut<'_, '_, '_, Repo, Signer, Cache>
where
    Repo: WriteRepository + cob::Store<Namespace = NodeId>,
    Cache: cob::cache::Update<Issue>,
{
    /// Reload the issue data from storage.
    pub fn reload(&mut self) -> Result<(), store::Error> {
        self.issue = self
            .store
            .get(&self.id)?
            .ok_or_else(|| store::Error::NotFound(TYPENAME.clone(), self.id))?;
        Ok(())
    }

    /// Get the issue id.
    #[must_use]
    pub fn id(&self) -> &ObjectId {
        &self.id
    }

    /// Assign one or more actors to an issue.
    pub fn assign(&mut self, assignees: impl IntoIterator<Item = Did>) -> Result<EntryId, Error> {
        self.transaction("Assign", |tx| tx.assign(assignees))
    }

    /// Set the issue title.
    pub fn edit(&mut self, title: cob::Title) -> Result<EntryId, Error> {
        self.transaction("Edit", |tx| tx.edit(title))
    }

    /// Set the issue description.
    pub fn edit_description(
        &mut self,
        description: impl ToString,
        embeds: impl IntoIterator<Item = Embed<Uri>>,
    ) -> Result<EntryId, Error> {
        let (id, _) = self.issue.root();
        let id = *id;
        self.transaction("Edit description", |tx| {
            tx.edit_comment(id, description, embeds.into_iter().collect())
        })
    }

    /// Lifecycle an issue.
    pub fn lifecycle(&mut self, state: State) -> Result<EntryId, Error> {
        self.transaction("Lifecycle", |tx| tx.lifecycle(state))
    }

    /// Comment on an issue.
    pub fn comment(
        &mut self,
        body: impl ToString,
        reply_to: CommentId,
        embeds: impl IntoIterator<Item = Embed<Uri>>,
    ) -> Result<EntryId, Error> {
        self.transaction("Comment", |tx| {
            tx.comment(body, reply_to, embeds.into_iter().collect())
        })
    }

    /// Edit a comment.
    pub fn edit_comment(
        &mut self,
        id: CommentId,
        body: impl ToString,
        embeds: impl IntoIterator<Item = Embed<Uri>>,
    ) -> Result<EntryId, Error> {
        self.transaction("Edit comment", |tx| {
            tx.edit_comment(id, body, embeds.into_iter().collect())
        })
    }

    /// Redact a comment.
    pub fn redact_comment(&mut self, id: CommentId) -> Result<EntryId, Error> {
        self.transaction("Redact comment", |tx| tx.redact_comment(id))
    }

    /// Label an issue.
    pub fn label(&mut self, labels: impl IntoIterator<Item = Label>) -> Result<EntryId, Error> {
        self.transaction("Label", |tx| tx.label(labels))
    }

    /// React to an issue comment.
    pub fn react(
        &mut self,
        to: CommentId,
        reaction: Reaction,
        active: bool,
    ) -> Result<EntryId, Error> {
        self.transaction("React", |tx| tx.react(to, reaction, active))
    }

    pub fn transaction<F>(&mut self, message: &str, operations: F) -> Result<EntryId, Error>
    where
        F: FnOnce(&mut Transaction<Issue, Repo>) -> Result<(), store::Error>,
    {
        let mut tx = Transaction::default();
        operations(&mut tx)?;

        let updated = tx.commit_with_reachability(message, self.id, &mut self.store.raw)?;
        self.cache
            .update(
                &self.store.as_ref().id(),
                &self.id,
                Some(&updated.object.object),
                &updated.unreachable_authors,
            )
            .map_err(|e| Error::CacheUpdate {
                id: self.id,
                err: e.into(),
            })?;
        self.issue = updated.object.object;

        Ok(updated.head)
    }
}

impl<Repo, Signer: crypto::Signer, Cache> Deref for IssueMut<'_, '_, '_, Repo, Signer, Cache> {
    type Target = Issue;

    fn deref(&self) -> &Self::Target {
        &self.issue
    }
}

pub struct Issues<'a, Repo, Access> {
    raw: store::Store<'a, Issue, Repo, Access>,
}

impl<'a, Repo, Access> Deref for Issues<'a, Repo, Access> {
    type Target = store::Store<'a, Issue, Repo, Access>;

    fn deref(&self) -> &Self::Target {
        &self.raw
    }
}

impl<Repo, Access> HasRepoId for Issues<'_, Repo, Access>
where
    Repo: HasRepoId,
{
    fn rid(&self) -> RepoId {
        self.raw.rid()
    }
}

/// Detailed information on issue states
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueCounts {
    pub open: usize,
    pub closed: usize,
}

impl IssueCounts {
    /// Total count.
    #[must_use]
    pub fn total(&self) -> usize {
        self.open + self.closed
    }
}

impl<'a, Repo, Access> Issues<'a, Repo, Access>
where
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
    Access: store::access::Access,
{
    /// Open an issues store.
    pub fn open(repository: &'a Repo, access: Access) -> Result<Self, RepositoryError> {
        let identity = repository.identity_head()?;
        let raw = store::Store::open(repository, access)?.identity(identity);

        Ok(Self { raw })
    }
}

impl<'a, 'b, Repo, Signer> Issues<'a, Repo, WriteAs<'b, Signer>>
where
    Repo: WriteRepository + cob::Store<Namespace = NodeId>,
    Signer: crypto::Signer,
{
    /// Get an issue mutably.
    pub fn get_mut<'g, Cache>(
        &'g mut self,
        id: &ObjectId,
        cache: &'g mut Cache,
    ) -> Result<IssueMut<'a, 'b, 'g, Repo, Signer, Cache>, Error> {
        let issue = self
            .raw
            .get(id)?
            .ok_or_else(move || store::Error::NotFound(TYPENAME.clone(), *id))?;

        Ok(IssueMut {
            id: *id,
            issue,
            store: self,
            cache,
        })
    }

    /// Create a new issue.
    pub fn create<'g, Cache>(
        &'g mut self,
        title: cob::Title,
        description: impl ToString,
        labels: &[Label],
        assignees: &[Did],
        embeds: impl IntoIterator<Item = Embed<Uri>>,
        cache: &'g mut Cache,
    ) -> Result<IssueMut<'a, 'b, 'g, Repo, Signer, Cache>, Error>
    where
        Cache: cob::cache::Update<Issue>,
    {
        let (id, issue) = Transaction::initial("Create issue", &mut self.raw, |tx, _| {
            tx.thread(description, embeds)?;
            tx.edit(title)?;

            if !assignees.is_empty() {
                tx.assign(assignees.to_owned())?;
            }
            if !labels.is_empty() {
                tx.label(labels.to_owned())?;
            }
            Ok(())
        })?;
        cache
            .update(&self.raw.as_ref().id(), &id, Some(&issue), &BTreeSet::new())
            .map_err(|e| Error::CacheUpdate { id, err: e.into() })?;

        Ok(IssueMut {
            id,
            issue,
            store: self,
            cache,
        })
    }

    /// Remove an issue.
    pub fn remove<C, G>(&mut self, id: &ObjectId) -> Result<(), store::Error>
    where
        C: cob::cache::Remove<Issue>,
    {
        self.raw.remove(id)
    }
}

impl<'a, Repo, Access> Issues<'a, Repo, Access>
where
    Repo: ReadRepository + cob::Store<Namespace = NodeId>,
    Access: store::access::Access,
{
    /// Get an issue.
    pub fn get(&self, id: &ObjectId) -> Result<Option<Issue>, store::Error> {
        self.raw.get(id)
    }

    /// Issues count by state.
    pub fn counts(&self) -> Result<IssueCounts, Error> {
        let all = self.all()?;
        let state_groups =
            all.filter_map(|s| s.ok())
                .fold(IssueCounts::default(), |mut state, (_, p)| {
                    match p.state() {
                        State::Open => state.open += 1,
                        State::Closed { .. } => state.closed += 1,
                    }
                    state
                });

        Ok(state_groups)
    }
}

/// Issue action.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    /// Assign issue to an actor.
    #[serde(rename = "assign")]
    Assign { assignees: BTreeSet<Did> },

    /// Edit issue title.
    #[serde(rename = "edit")]
    Edit { title: cob::Title },

    /// Transition to a different state.
    #[serde(rename = "lifecycle")]
    Lifecycle { state: State },

    /// Modify issue labels.
    #[serde(rename = "label")]
    Label { labels: BTreeSet<Label> },

    /// Comment on a thread.
    #[serde(rename_all = "camelCase")]
    #[serde(rename = "comment")]
    Comment {
        /// Comment body.
        body: String,
        /// Comment this is a reply to.
        /// Should be [`None`] if it's the top-level comment.
        /// Should be the root [`CommentId`] if it's a top-level comment.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<CommentId>,
        /// Embedded content.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        embeds: Vec<Embed<Uri>>,
    },

    /// Edit a comment.
    #[serde(rename = "comment.edit")]
    CommentEdit {
        /// Comment being edited.
        id: CommentId,
        /// New value for the comment body.
        body: String,
        /// New value for the embeds list.
        embeds: Vec<Embed<Uri>>,
    },

    /// Redact a change. Not all changes can be redacted.
    #[serde(rename = "comment.redact")]
    CommentRedact { id: CommentId },

    /// React to a comment.
    #[serde(rename = "comment.react")]
    CommentReact {
        id: CommentId,
        reaction: Reaction,
        active: bool,
    },
}

impl CobAction for Action {
    fn try_for_each_oid<E>(&self, check: impl Fn(&git::Oid) -> Result<(), E>) -> Result<(), E> {
        match self {
            Self::Comment { reply_to, .. } => reply_to.iter().try_for_each(check),
            Self::CommentEdit { id, .. }
            | Self::CommentRedact { id }
            | Self::CommentReact { id, .. } => check(id),
            Self::Assign { .. }
            | Self::Edit { .. }
            | Self::Lifecycle { .. }
            | Self::Label { .. } => Ok(()),
        }
    }

    fn produces_identifier(&self) -> bool {
        matches!(self, Self::Comment { .. })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use nonempty::NonEmpty;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::cob::change::{Storage as _, Template};
    use crate::cob::object::Storage as _;
    use crate::cob::{ActorId, Reaction, store::CobWithType};
    use crate::crypto::{Signer as _, SigningKey};
    use crate::git::Oid;
    use crate::issue::cache::Issues as _;
    use crate::test::arbitrary;
    use crate::{assert_matches, test};

    #[cfg(feature = "unstable-sha256")]
    #[test]
    fn mixed_format_reply_leaves_issue_unchanged() {
        use crate::cob::test::SignerOpExt as _;
        use crate::test::storage::MockRepository;

        let repo = MockRepository::new(Oid::ZERO_SHA1.into(), arbitrary::r#gen(1));
        let format = repo.object_format();
        let mut alice = SigningKey::mock(49);
        let comment = |reply_to| Action::Comment {
            body: "Comment".into(),
            reply_to,
            embeds: vec![],
        };
        let root = alice.op::<Issue>([comment(None)], format);
        let mut issue = Issue::from_root(root, &repo).unwrap();
        let before = issue.clone();
        let update = alice.op::<Issue>(
            [
                Action::Edit {
                    title: cob::Title::new("Edited").unwrap(),
                },
                comment(Some(Oid::ZERO_SHA256)),
            ],
            format,
        );
        assert!(matches!(
            issue.op(update, [], &repo),
            Err(Error::ObjectFormat(_))
        ));
        assert_eq!(issue, before);
    }

    #[test]
    fn concurrency() {
        let t = test::setup::Network::default();

        let mut alice_issues = Cache::no_cache(&*t.alice.repo, &t.alice.signer).unwrap();
        let mut bob_issues = Cache::no_cache(&*t.bob.repo, &t.bob.signer).unwrap();
        let mut eve_issues = Cache::no_cache(&*t.eve.repo, &t.eve.signer).unwrap();
        let mut issue_alice = alice_issues
            .create(
                cob::Title::new("Alice Issue").unwrap(),
                "Alice's comment",
                &[],
                &[],
                [],
            )
            .unwrap();
        let id = *issue_alice.id();

        t.bob.repo.fetch(&t.alice);
        t.eve.repo.fetch(&t.alice);

        let mut issue_eve = eve_issues.get_mut(&id).unwrap();
        let mut issue_bob = bob_issues.get_mut(&id).unwrap();

        issue_bob.comment("Bob's reply", *id, vec![]).unwrap();
        issue_alice.comment("Alice's reply", *id, vec![]).unwrap();

        assert_eq!(issue_bob.comments().count(), 2);
        assert_eq!(issue_alice.comments().count(), 2);

        t.bob.repo.fetch(&t.alice);
        issue_bob.reload().unwrap();
        assert_eq!(issue_bob.comments().count(), 3);

        t.alice.repo.fetch(&t.bob);
        issue_alice.reload().unwrap();
        assert_eq!(issue_alice.comments().count(), 3);

        let bob_comments = issue_bob
            .comments()
            .map(|(_, c)| c.body())
            .collect::<Vec<_>>();
        let alice_comments = issue_alice
            .comments()
            .map(|(_, c)| c.body())
            .collect::<Vec<_>>();

        assert_eq!(bob_comments, alice_comments);

        t.eve.repo.fetch(&t.alice);

        let eve_reply = issue_eve.comment("Eve's reply", *id, vec![]).unwrap();

        t.bob.repo.fetch(&t.eve);
        t.alice.repo.fetch(&t.eve);

        issue_alice.reload().unwrap();
        issue_bob.reload().unwrap();
        issue_eve.reload().unwrap();

        assert_eq!(issue_eve.comments().count(), 4);
        assert_eq!(issue_bob.comments().count(), 4);
        assert_eq!(issue_alice.comments().count(), 4);

        let (first, _) = issue_bob.comments().next().unwrap();
        let (last, _) = issue_bob.comments().last().unwrap();

        assert_eq!(*first, *issue_alice.id);
        assert_eq!(*last, eve_reply);
    }

    #[test]
    fn ordering() {
        assert!(CloseReason::Solved > CloseReason::Other);
        assert!(
            State::Open
                > State::Closed {
                    reason: CloseReason::Solved
                }
        );
    }

    #[test]
    fn issue_create_and_assign() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let assignee = Did::from(arbitrary::r#gen::<ActorId>(1));
        let assignee_two = Did::from(arbitrary::r#gen::<ActorId>(1));
        let issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[assignee],
                [],
            )
            .unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let assignees: Vec<_> = issue.assignees().cloned().collect::<Vec<_>>();

        assert_eq!(1, assignees.len());
        assert!(assignees.contains(&assignee));

        let mut issue = issues.get_mut(&id).unwrap();
        issue.assign([assignee, assignee_two]).unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let assignees: Vec<_> = issue.assignees().cloned().collect::<Vec<_>>();

        assert_eq!(2, assignees.len());
        assert!(assignees.contains(&assignee));
        assert!(assignees.contains(&assignee_two));
    }

    #[test]
    fn issue_create_and_reassign() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let assignee = Did::from(arbitrary::r#gen::<ActorId>(1));
        let assignee_two = Did::from(arbitrary::r#gen::<ActorId>(1));
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[assignee, assignee_two],
                [],
            )
            .unwrap();

        issue.assign([assignee_two]).unwrap();
        issue.assign([assignee_two]).unwrap();
        issue.reload().unwrap();

        let assignees: Vec<_> = issue.assignees().cloned().collect::<Vec<_>>();

        assert_eq!(1, assignees.len());
        assert!(assignees.contains(&assignee_two));

        issue.assign([]).unwrap();
        issue.reload().unwrap();

        assert_eq!(0, issue.assignees().count());
    }

    #[test]
    fn issue_create_and_get() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let created = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        let (id, created) = (created.id, created.issue);
        let issue = issues.get(&id).unwrap().unwrap();

        assert_eq!(created, issue);
        assert_eq!(issue.title(), "My first issue");
        assert_eq!(issue.author().id, Did::from(node.signer.public_key()));
        assert_eq!(issue.description(), "Blah blah blah.");
        assert_eq!(issue.comments().count(), 1);
        assert_eq!(issue.state(), &State::Open);
    }

    #[test]
    fn issue_create_and_change_state() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        issue
            .lifecycle(State::Closed {
                reason: CloseReason::Other,
            })
            .unwrap();

        let id = issue.id;
        let mut issue = issues.get_mut(&id).unwrap();

        assert_eq!(
            *issue.state(),
            State::Closed {
                reason: CloseReason::Other
            }
        );

        issue.lifecycle(State::Open).unwrap();
        let issue = issues.get(&id).unwrap().unwrap();

        assert_eq!(*issue.state(), State::Open);
    }

    #[test]
    fn issue_create_and_unassign() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let [assignee, assignee_two] = arbitrary::array_distinct::<2, _>();

        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[assignee, assignee_two],
                [],
            )
            .unwrap();
        assert_eq!(2, issue.assignees().count());

        issue.assign([assignee_two]).unwrap();
        issue.reload().unwrap();

        let assignees: Vec<_> = issue.assignees().cloned().collect::<Vec<_>>();

        assert_eq!(1, assignees.len());
        assert!(assignees.contains(&assignee_two));
    }

    #[test]
    fn issue_edit() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        issue.edit(cob::Title::new("Sorry typo").unwrap()).unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let r = issue.title();

        assert_eq!(r, "Sorry typo");
    }

    #[test]
    fn issue_edit_description() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        issue
            .edit_description("Bob Loblaw law blog", vec![])
            .unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let desc = issue.description();

        assert_eq!(desc, "Bob Loblaw law blog");
    }

    #[test]
    fn issue_react() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        let (comment, _) = issue.root();
        let comment = *comment;
        let reaction = Reaction::new('🥳').unwrap();
        issue.react(comment, reaction, true).unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let reactions = issue.comment(&comment).unwrap().reactions();
        let authors = reactions.get(&reaction).unwrap();

        assert_eq!(*authors.first().unwrap(), node.signer.public_key());

        // TODO: Test multiple reactions from same author and different authors
    }

    #[test]
    fn issue_reply() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();
        let (root, _) = issue.root();
        let root = *root;

        let c1 = issue.comment("Hi hi hi.", root, vec![]).unwrap();
        let c2 = issue.comment("Ha ha ha.", root, vec![]).unwrap();

        let id = issue.id;
        let mut issue = issues.get_mut(&id).unwrap();
        let (_, reply1) = &issue.replies_to(&root).next().unwrap();
        let (_, reply2) = &issue.replies_to(&root).nth(1).unwrap();

        assert_eq!(reply1.body(), "Hi hi hi.");
        assert_eq!(reply2.body(), "Ha ha ha.");

        issue.comment("Re: Hi.", c1, vec![]).unwrap();
        issue.comment("Re: Ha.", c2, vec![]).unwrap();
        issue.comment("Re: Ha. Ha.", c2, vec![]).unwrap();
        issue.comment("Re: Ha. Ha. Ha.", c2, vec![]).unwrap();

        let issue = issues.get(&id).unwrap().unwrap();

        assert_eq!(issue.replies_to(&c1).next().unwrap().1.body(), "Re: Hi.");
        assert_eq!(issue.replies_to(&c2).next().unwrap().1.body(), "Re: Ha.");
        assert_eq!(
            issue.replies_to(&c2).nth(1).unwrap().1.body(),
            "Re: Ha. Ha."
        );
        assert_eq!(
            issue.replies_to(&c2).nth(2).unwrap().1.body(),
            "Re: Ha. Ha. Ha."
        );
    }

    #[test]
    fn issue_label() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let bug_label = Label::new("bug").unwrap();
        let ux_label = Label::new("ux").unwrap();
        let wontfix_label = Label::new("wontfix").unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                std::slice::from_ref(&ux_label),
                &[],
                [],
            )
            .unwrap();

        issue.label([ux_label.clone(), bug_label.clone()]).unwrap();
        issue
            .label([ux_label.clone(), bug_label.clone(), wontfix_label.clone()])
            .unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let labels = issue.labels().cloned().collect::<Vec<_>>();

        assert!(labels.contains(&ux_label));
        assert!(labels.contains(&bug_label));
        assert!(labels.contains(&wontfix_label));
    }

    fn legacy_entry(
        repo: &storage::git::Repository,
        signer: &SigningKey,
        parents: Vec<Oid>,
        actions: &[Action],
    ) -> Oid {
        test::cob::store_tree_only_entry(repo, signer, &TYPENAME, parents, actions, vec![])
    }

    fn reparent_as_tree_only(
        repo: &storage::git::Repository,
        entry: Oid,
        new_parent: Oid,
        timestamp: i64,
    ) -> Oid {
        let resource = repo.identity_head().unwrap();
        test::cob::reparent_as_tree_only(repo, entry, new_parent, Some(resource), timestamp)
    }

    fn publish(
        repo: &storage::git::Repository,
        signer: &SigningKey,
        object: &ObjectId,
        entry: Oid,
    ) {
        test::cob::publish(repo, signer, &TYPENAME, object, entry);
    }

    fn comment(body: &str) -> Action {
        Action::Comment {
            body: body.to_owned(),
            reply_to: None,
            embeds: vec![],
        }
    }

    fn legacy_closed_issue(
        repo: &storage::git::Repository,
        signer: &SigningKey,
    ) -> (ObjectId, Oid) {
        let issue = ObjectId::from(legacy_entry(repo, signer, vec![], &[comment("Old")]));
        let close = legacy_entry(repo, signer, vec![*issue], &[close()]);
        publish(repo, signer, &issue, close);

        (issue, close)
    }

    #[test]
    fn auto_restore_follows_signed_history_before_pruning() {
        use crate::storage::SignRepository as _;

        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let alice = &node.signer;
        let bob = SigningKey::mock(42);
        let id = ObjectId::from(legacy_entry(&repo, alice, vec![], &[comment("Issue")]));
        publish(&repo, alice, &id, *id);
        repo.sign_refs(alice).unwrap();

        // Only Alice's latest published tip reveals Bob's tree-signed reply.
        let reply = legacy_entry(&repo, &bob, vec![*id], &[comment("Reply")]);
        publish(&repo, &bob, &id, reply);
        repo.sign_refs(&bob).unwrap();
        let tip = legacy_entry(&repo, alice, vec![reply], &[close()]);
        publish(&repo, alice, &id, tip);
        repo.sign_refs(alice).unwrap();
        for signer in [alice, &bob] {
            cob::object::Storage::remove(&*repo, signer.public_key(), &TYPENAME, &id).unwrap();
            repo.sign_refs(signer).unwrap();
        }
        publish(&repo, &SigningKey::mock(43), &id, *id);

        let load =
            |enabled| cob::get_with_restore::<Issue, _>(&*repo, &TYPENAME, &id, enabled).unwrap();
        assert!(load(false).is_none());
        assert_eq!(repo.objects(&TYPENAME, &id).unwrap().iter().count(), 1);
        let restored = load(true).unwrap();
        assert_eq!(restored.history.len(), 3);
        assert_eq!(restored.object.comments().count(), 2);
        assert_eq!(repo.objects(&TYPENAME, &id).unwrap().iter().count(), 3);
        assert_eq!(load(false).unwrap().history.len(), 3);
    }

    #[test]
    fn auto_restore_does_not_fall_back_to_an_older_target() {
        use crate::storage::{SignRepository as _, refs::sigrefs::git::Committer};

        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let alice = &node.signer;
        let author = alice.public_key();
        let (id, tip) = legacy_closed_issue(&repo, alice);
        let mut refs = repo.sign_refs(alice).unwrap().refs().clone();
        let name = crate::git::refs::storage::cob_with_namespace(author, &TYPENAME, &id);
        let missing = "1111111111111111111111111111111111111111".parse().unwrap();
        refs.insert(name.strip_namespace().to_ref_string(), missing);
        refs.save(*author, Committer::from_env_or_now(author), &*repo, alice)
            .unwrap();
        cob::object::Storage::remove(&*repo, author, &TYPENAME, &id).unwrap();
        publish(&repo, &SigningKey::mock(42), &id, tip);

        let issue = cob::get_with_restore::<Issue, _>(&*repo, &TYPENAME, &id, true).unwrap();
        assert!(issue.is_none());
        assert_eq!(repo.objects(&TYPENAME, &id).unwrap().iter().count(), 1);
    }

    #[test]
    fn legacy_entry_replayed_on_a_tree_only_issue_is_dropped() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mallory = SigningKey::mock(!1);
        let (_old, close) = legacy_closed_issue(&repo, &node.signer);
        let target = ObjectId::from(legacy_entry(&repo, &node.signer, vec![], &[comment("B")]));
        publish(&repo, &node.signer, &target, *target);

        let replayed = reparent_as_tree_only(&repo, close, *target, 1_900_000_000);
        publish(&repo, &mallory, &target, replayed);

        assert_matches!(issues.get(&target).unwrap().unwrap().state(), State::Open);
    }

    #[test]
    fn remove_preserves_a_tree_only_ancestor_of_another_tip() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let (id, tip) = legacy_closed_issue(&repo, &node.signer);
        let bob = SigningKey::mock(42);

        let reply = legacy_entry(&repo, &bob, vec![tip], &[comment("Reply")]);
        let next = store_entry(&repo, &bob, vec![reply], comment("Follow-up"));
        let sibling = store_entry(&repo, &bob, vec![*id], comment("Sibling"));

        // Bob may build on our tip, share only the root, or point at
        // the same commit. In all cases he needs our ref.
        for (target, count) in [(next, 4), (sibling, 3), (tip, 2)] {
            publish(&repo, &bob, &id, target);
            assert_matches!(
                issues.remove(&id),
                Err(Error::Store(store::Error::RequiredRef(required))) if required == id
            );
            assert_eq!(store::ops(&id, &TYPENAME, &*repo).unwrap().len(), count);
        }
    }

    #[test]
    fn cached_edit_reports_a_pruned_root() {
        use crate::cob::cache::{StoreWriter, migrate};
        let test::setup::NodeWithRepo { node, repo } = test::setup::NodeWithRepo::default();
        let db = StoreWriter::memory()
            .unwrap()
            .with_migrations(&node.storage, migrate::ignore)
            .unwrap();
        let store = Issues::open(&*repo, WriteAs::new(&node.signer)).unwrap();
        let mut issues = Cache::open(store, db);
        let bob = SigningKey::mock(42);
        let root = legacy_entry(&repo, &bob, vec![], &[comment("Issue")]);
        let id = root.into();
        publish(&repo, &node.signer, &id, root);
        issues.write(&id).unwrap();

        let Err(cache::Error::PrunedRoot(err)) = issues.get_mut(&id) else {
            panic!("expected a pruned root");
        };
        assert_eq!(err.id, id);
        assert_eq!(err.authors, BTreeSet::from([*bob.public_key()]));
    }

    #[test]
    fn local_writes_cache_reachability_from_surviving_refs() {
        use crate::cob::cache::{StoreWriter, migrate};
        let test::setup::NodeWithRepo { node, repo } = test::setup::NodeWithRepo::default();
        let db = StoreWriter::memory()
            .unwrap()
            .with_migrations(&node.storage, migrate::ignore)
            .unwrap();
        let store = Issues::open(&*repo, WriteAs::new(&node.signer)).unwrap();
        let mut issues = Cache::open(store, db);
        let id = issues
            .create(cob::Title::new("Bug").unwrap(), "Details", &[], &[], [])
            .unwrap()
            .id;
        let bob = SigningKey::mock(42);
        let reply = legacy_entry(&repo, &bob, vec![*id], &[comment("Reply")]);
        publish(&repo, &SigningKey::mock(43), &id, reply);

        // Our update can proceed on a separate branch.
        issues
            .get_mut(&id)
            .unwrap()
            .comment("Other", *id, [])
            .unwrap();
        let loaded = issues.get_with_reachability(&id).unwrap();
        assert_eq!(
            loaded.unreachable_authors,
            BTreeSet::from([*bob.public_key()])
        );
        assert_eq!(loaded.object.unwrap().comments().count(), 2);

        // Our ref disappears, but the other branch still exposes Bob's reply.
        issues.remove(&id).unwrap();
        let loaded = issues.get_with_reachability(&id).unwrap();
        assert_eq!(
            loaded.unreachable_authors,
            BTreeSet::from([*bob.public_key()])
        );
        assert_eq!(loaded.object.unwrap().comments().count(), 1);
    }

    #[test]
    fn remove_allows_tree_only_replies_to_a_dual_signed_root() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let id = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let bob = SigningKey::mock(42);
        let reply = store_entry(&repo, &bob, vec![*id], comment("Reply"));
        let next = legacy_entry(&repo, &bob, vec![reply], &[comment("Follow-up")]);
        publish(&repo, &bob, &id, next);

        // Bob's own ref covers his tree-only operation.
        issues.remove(&id).unwrap();
        assert_eq!(store::ops(&id, &TYPENAME, &*repo).unwrap().len(), 3);

        // Merging a separate dual-signed branch does not change that.
        let tip = store_entry(&repo, &node.signer, vec![*id], comment("Separate branch"));
        publish(&repo, &node.signer, &id, tip);
        let child = store_entry(&repo, &bob, vec![tip, next], comment("Merge"));
        publish(&repo, &bob, &id, child);
        issues.remove(&id).unwrap();
        assert_eq!(store::ops(&id, &TYPENAME, &*repo).unwrap().len(), 5);
    }

    #[test]
    fn remove_preserves_tree_only_operations_in_our_draft() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let (id, tip) = legacy_closed_issue(&repo, &node.signer);
        let local = node.signer.public_key();
        let name = git::refs::storage::draft::cob(local, &TYPENAME, &id);
        let draft = store_entry(&repo, &node.signer, vec![tip], comment("Draft"));
        repo.backend
            .reference(name.as_str(), draft.into(), true, "test")
            .unwrap();
        assert_matches!(
            issues.remove(&id),
            Err(Error::Store(store::Error::RequiredRef(required))) if required == id
        );

        repo.backend
            .find_reference(name.as_str())
            .unwrap()
            .delete()
            .unwrap();
        issues.remove(&id).unwrap();
        assert!(issues.get(&id).unwrap().is_none());
    }

    #[test]
    fn tree_only_updates_follow_the_authors_namespace_tip() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let bob = SigningKey::mock(42);
        let first = legacy_entry(&repo, &bob, vec![*issue], &[comment("First")]);
        let second = legacy_entry(&repo, &bob, vec![first], &[comment("Second")]);
        // A delegate's dual-signed merge cannot vouch for Bob's entries.
        let cover = store_entry(&repo, &node.signer, vec![*issue, second], comment("Cover"));
        publish(&repo, &node.signer, &issue, cover);
        let count = || store::ops(&issue, &TYPENAME, &*repo).unwrap().len();

        // Even a signed merge with a valid second path depends on both parents.
        assert_eq!(count(), 1);
        publish(&repo, &bob, &issue, first);
        assert_eq!(count(), 2);
        cob::object::Storage::update(&*repo, bob.public_key(), &TYPENAME, &issue, &second).unwrap();
        // The namespace tip is trusted even before refs are signed.
        assert_eq!(count(), 4);

        // Switching branches leaves only the shared ancestor and the new reply.
        let other = legacy_entry(&repo, &bob, vec![first], &[comment("Other")]);
        publish(&repo, &bob, &issue, other);
        assert_eq!(count(), 3);
    }

    #[test]
    fn legacy_ancestors_of_a_dual_entry_are_kept() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = ObjectId::from(legacy_entry(&repo, &node.signer, vec![], &[comment("A")]));
        let reply = legacy_entry(&repo, &node.signer, vec![*issue], &[comment("Reply")]);
        publish(&repo, &node.signer, &issue, reply);

        issues
            .get_mut(&issue)
            .unwrap()
            .label([Label::new("bug").unwrap()])
            .unwrap();

        let issue_ = issues.get(&issue).unwrap().unwrap();
        assert_eq!(issue_.comments().count(), 2);
        assert_eq!(issue_.labels().count(), 1);
        assert_eq!(store::ops(&issue, &TYPENAME, &*repo).unwrap().len(), 3);
    }

    #[test]
    fn replay_after_non_delegate_comment_is_dropped() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mallory = SigningKey::mock(!1);
        let (_old, close) = legacy_closed_issue(&repo, &node.signer);
        let target = ObjectId::from(legacy_entry(&repo, &node.signer, vec![], &[comment("B")]));
        publish(&repo, &node.signer, &target, *target);

        // Mallory replays Maya's tree-only close after her own comment.
        let mallory_comment = store_entry(&repo, &mallory, vec![*target], comment("Mine"));
        publish(&repo, &mallory, &target, mallory_comment);

        let replayed = reparent_as_tree_only(&repo, close, mallory_comment, 1_900_000_000);
        publish(&repo, &mallory, &target, replayed);

        assert_matches!(issues.get(&target).unwrap().unwrap().state(), State::Open);
    }

    #[test]
    fn v1_10_contributor_can_still_comment_after_delegate_dual_entry() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let contributor = SigningKey::mock(!2);
        let issue = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;

        // A legacy client replies to a dual-signed issue.
        let reply = legacy_entry(
            &repo,
            &contributor,
            vec![*issue],
            &[Action::Comment {
                body: "From v1.10".to_owned(),
                reply_to: Some(*issue),
                embeds: vec![],
            }],
        );
        publish(&repo, &contributor, &issue, reply);

        let loaded = issues.get(&issue).unwrap().unwrap();
        assert_eq!(loaded.comments().count(), 2);
        assert_eq!(store::ops(&issue, &TYPENAME, &*repo).unwrap().len(), 2);
    }

    #[test]
    fn old_client_entry_by_same_author_on_a_dual_issue_is_kept() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;

        // Maya comments on her own dual-signed issue with an old (tree-only) client.
        let legacy = legacy_entry(&repo, &node.signer, vec![*issue], &[comment("Old")]);
        publish(&repo, &node.signer, &issue, legacy);

        assert_eq!(issues.get(&issue).unwrap().unwrap().comments().count(), 2);
        assert_eq!(store::ops(&issue, &TYPENAME, &*repo).unwrap().len(), 2);
    }

    #[test]
    fn legacy_entry_replayed_on_a_dual_issue_is_dropped() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mallory = SigningKey::mock(!1);
        let (_old, close) = legacy_closed_issue(&repo, &node.signer);
        let target = ObjectId::from(legacy_entry(&repo, &node.signer, vec![], &[comment("B")]));
        publish(&repo, &node.signer, &target, *target);

        // Maya comments with new (dual-signed) code, and Mallory replays Maya's close
        // as a sibling on the old tree-only root with a backdated timestamp (100).
        issues
            .get_mut(&target)
            .unwrap()
            .comment("New", *target, vec![])
            .unwrap();
        let replayed = reparent_as_tree_only(&repo, close, *target, 100);
        publish(&repo, &mallory, &target, replayed);

        let issue = issues.get(&target).unwrap().unwrap();
        assert_eq!(*issue.state(), State::Open);
        assert_eq!(issue.comments().count(), 2);
        assert_eq!(store::ops(&target, &TYPENAME, &*repo).unwrap().len(), 2);
    }

    #[test]
    fn replayed_entry_with_a_non_delegate_entry_on_top_is_dropped() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mallory = SigningKey::mock(!1);
        let (_old, close) = legacy_closed_issue(&repo, &node.signer);
        let target = ObjectId::from(legacy_entry(&repo, &node.signer, vec![], &[comment("B")]));
        publish(&repo, &node.signer, &target, *target);
        issues
            .get_mut(&target)
            .unwrap()
            .comment("New", *target, vec![])
            .unwrap();

        // Mallory replays Maya's close as a backdated sibling on `*target` next to Maya's new
        // comment, and comments on top of it with her own dual-signed entry.
        // Both entries depend on a change outside Maya's published history.
        let replayed = reparent_as_tree_only(&repo, close, *target, 100);
        let on_top = store_entry(&repo, &mallory, vec![replayed], comment("Mine"));
        publish(&repo, &mallory, &target, on_top);

        let issue = issues.get(&target).unwrap().unwrap();
        assert_eq!(*issue.state(), State::Open);
        assert_eq!(issue.comments().count(), 2);
        assert_eq!(store::ops(&target, &TYPENAME, &*repo).unwrap().len(), 2);
    }

    #[test]
    fn issue_replayed_delegate_actions_are_rejected() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mallory = SigningKey::mock(!1);
        let bug = Label::new("bug").unwrap();

        // Maya creates Issue #1, labels it, closes it, then reopens it.
        let mut issue_1 = issues
            .create(
                cob::Title::new("Issue 1").unwrap(),
                "First issue",
                &[],
                &[],
                [],
            )
            .unwrap();
        let id_1 = issue_1.id;
        let label_entry = issue_1.label([bug.clone()]).unwrap();
        let close_entry = issue_1
            .lifecycle(State::Closed {
                reason: CloseReason::Solved,
            })
            .unwrap();
        let reopen_entry = issue_1.lifecycle(State::Open).unwrap();

        // Maya creates Issue #2 (open, no labels).
        let issue_2 = issues
            .create(
                cob::Title::new("Issue 2").unwrap(),
                "Second issue",
                &[],
                &[],
                [],
            )
            .unwrap();
        let id_2 = issue_2.id;

        // Cross-COB replay: Mallory replays Maya's close and label from Issue #1 onto Issue #2.
        let replayed_label = reparent_as_tree_only(&repo, label_entry, *id_2, 1_900_000_000);
        let replayed_close =
            reparent_as_tree_only(&repo, close_entry, replayed_label, 1_900_000_001);
        publish(&repo, &mallory, &id_2, replayed_close);

        let loaded_2 = issues.get(&id_2).unwrap().unwrap();
        assert_eq!(
            *loaded_2.state(),
            State::Open,
            "replayed close from Issue #1 must not close Issue #2"
        );
        assert_eq!(
            loaded_2.labels().count(),
            0,
            "replayed label from Issue #1 must not apply to Issue #2"
        );

        // Same-COB replay: Mallory replays Maya's old close on top of the reopen in Issue #1.
        assert_eq!(*issues.get(&id_1).unwrap().unwrap().state(), State::Open);
        let ops_before = store::ops(&id_1, &TYPENAME, &*repo).unwrap().len();
        let replayed_same_close =
            reparent_as_tree_only(&repo, close_entry, reopen_entry, 1_900_000_002);
        publish(&repo, &mallory, &id_1, replayed_same_close);

        let loaded_1 = issues.get(&id_1).unwrap().unwrap();
        assert_eq!(
            *loaded_1.state(),
            State::Open,
            "replayed old close on top of reopen in Issue #1 must be rejected"
        );
        assert_eq!(
            store::ops(&id_1, &TYPENAME, &*repo).unwrap().len(),
            ops_before,
            "replayed entry must not remain in evaluated Issue #1 history"
        );
    }

    #[test]
    fn issue_comment() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let author = node.signer.public_key();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        // The root thread op id is always the same.
        let (c0, _) = issue.root();
        let c0 = *c0;

        issue.comment("Ho ho ho.", c0, vec![]).unwrap();
        issue.comment("Ha ha ha.", c0, vec![]).unwrap();

        let id = issue.id;
        let issue = issues.get(&id).unwrap().unwrap();
        let (_, c0) = &issue.comments().next().unwrap();
        let (_, c1) = &issue.comments().nth(1).unwrap();
        let (_, c2) = &issue.comments().nth(2).unwrap();

        assert_eq!(c0.body(), "Blah blah blah.");
        assert_eq!(c0.author(), author);
        assert_eq!(c1.body(), "Ho ho ho.");
        assert_eq!(c1.author(), author);
        assert_eq!(c2.body(), "Ha ha ha.");
        assert_eq!(c2.author(), author);
    }

    #[test]
    fn issue_comment_redact() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        // The root thread op id is always the same.
        let (c0, _) = issue.root();
        let c0 = *c0;

        let comment = issue.comment("Ho ho ho.", c0, vec![]).unwrap();
        issue.reload().unwrap();
        assert_eq!(issue.comments().count(), 2);

        issue.redact_comment(comment).unwrap();
        assert_eq!(issue.comments().count(), 1);

        // Can't redact root comment.
        issue.redact_comment(*issue.id).unwrap_err();
    }

    #[test]
    fn issue_state_serde() {
        assert_eq!(
            serde_json::to_value(State::Open).unwrap(),
            serde_json::json!({ "status": "open" })
        );

        assert_eq!(
            serde_json::to_value(State::Closed {
                reason: CloseReason::Solved
            })
            .unwrap(),
            serde_json::json!({ "status": "closed", "reason": "solved" })
        );
    }

    #[test]
    fn issue_all() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        issues
            .create(cob::Title::new("First").unwrap(), "Blah", &[], &[], [])
            .unwrap();
        issues
            .create(cob::Title::new("Second").unwrap(), "Blah", &[], &[], [])
            .unwrap();
        issues
            .create(cob::Title::new("Third").unwrap(), "Blah", &[], &[], [])
            .unwrap();

        let issues = issues
            .list()
            .unwrap()
            .map(|r| r.map(|loaded| loaded.object.unwrap()))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        assert_eq!(issues.len(), 3);

        issues.iter().find(|i| i.title() == "First").unwrap();
        issues.iter().find(|i| i.title() == "Second").unwrap();
        issues.iter().find(|i| i.title() == "Third").unwrap();
    }

    #[test]
    fn issue_multilines() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let created = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.\nYah yah yah",
                &[],
                &[],
                [],
            )
            .unwrap();

        let (id, created) = (created.id, created.issue);
        let issue = issues.get(&id).unwrap().unwrap();

        assert_eq!(created, issue);
        assert_eq!(issue.title(), "My first issue");
        assert_eq!(issue.author().id, Did::from(node.signer.public_key()));
        assert_eq!(issue.description(), "Blah blah blah.\nYah yah yah");
        assert_eq!(issue.comments().count(), 1);
        assert_eq!(issue.state(), &State::Open);
    }

    /// Point `signer`'s ref for `issue` at `entry`.
    fn write_cob_ref(
        repo: &storage::git::Repository,
        signer: &SigningKey,
        issue: &IssueId,
        entry: Oid,
    ) {
        let name =
            crate::git::refs::storage::cob_with_namespace(signer.public_key(), &TYPENAME, issue);

        repo.backend
            .reference(name.as_str(), entry.into(), true, "test")
            .unwrap();
    }

    /// Store a signed issue entry with the given COB parents, without moving any ref.
    fn store_entry(
        repo: &storage::git::Repository,
        signer: &SigningKey,
        parents: Vec<Oid>,
        action: Action,
    ) -> Oid {
        let resource = repo.identity_head().unwrap();
        let template = Template {
            version: Default::default(),
            type_name: TYPENAME.clone(),
            tips: parents,
            message: String::from("test"),
            embeds: vec![],
            contents: NonEmpty::new(store::encoding::encode(action).unwrap()),
        };

        repo.store(Some(resource), vec![], signer, template)
            .unwrap()
            .id
    }

    /// Write a plain Git commit that is not a COB entry.
    fn plain_commit(repo: &storage::git::Repository) -> Oid {
        let tree = repo.backend.treebuilder(None).unwrap().write().unwrap();
        let tree = repo.backend.find_tree(tree).unwrap();
        let sig = crate::git::raw::Signature::now("test", "test@example.com").unwrap();

        repo.backend
            .commit(None, &sig, &sig, "not a COB entry", &tree, &[])
            .unwrap()
            .into()
    }

    fn close() -> Action {
        Action::Lifecycle {
            state: State::Closed {
                reason: CloseReason::Other,
            },
        }
    }

    #[test]
    fn retrieval_reports_unreachable_authors() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let (id, tip) = legacy_closed_issue(&repo, &node.signer);
        let bob = SigningKey::mock(42);
        let reply = legacy_entry(&repo, &bob, vec![tip], &[comment("Reply")]);
        write_cob_ref(&repo, &node.signer, &id, reply);

        let issues = Issues::open(&*repo, store::access::ReadOnly).unwrap();
        let load = || issues.get_with_reachability(&id).unwrap();
        let loaded = load();
        assert_eq!(
            loaded.unreachable_authors,
            BTreeSet::from([*bob.public_key()])
        );
        assert_eq!(loaded.object, issues.get(&id).unwrap());
        let mut listed = issues.all_with_reachability().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed.next().unwrap(), loaded);

        write_cob_ref(&repo, &bob, &id, reply);
        assert!(load().unreachable_authors.is_empty());
    }

    #[test]
    fn clean_preserves_public_and_draft_ancestors() {
        use crate::storage::SignRepository as _;

        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let id = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let local = node.signer.public_key();
        let reply = |signer: &SigningKey| {
            let entry = legacy_entry(&repo, signer, vec![*id], &[close()]);
            write_cob_ref(&repo, signer, &id, entry);
            repo.sign_refs(signer).unwrap();
            entry
        };
        let bob = reply(&SigningKey::mock(1));
        let carol = reply(&SigningKey::mock(2));
        let eve = SigningKey::mock(3);
        reply(&eve);

        // One COB ref depends indirectly on Bob's operation and the other
        // directly on Carol's. Neither depends on Eve's.
        let parent = store_entry(&repo, &node.signer, vec![bob], close());
        let public = store_entry(&repo, &node.signer, vec![parent], close());
        write_cob_ref(&repo, &node.signer, &id, public);
        repo.sign_refs(&node.signer).unwrap();
        let draft = legacy_entry(&repo, &node.signer, vec![carol], &[close()]);
        let name = git::refs::storage::draft::cob(local, &TYPENAME, &id);
        repo.backend
            .reference(name.as_str(), draft.into(), true, "test")
            .unwrap();

        let missing = || {
            let mut refs = repo.objects(&TYPENAME, &id).unwrap();
            refs.push(cob::object::Reference {
                name: name.to_ref_string(),
                target: cob::object::Commit {
                    id: repo.backend.refname_to_id(name.as_str()).unwrap().into(),
                },
            });
            radicle_cob::info::reachability(&*repo, &TYPENAME, &id, &refs).unreachable_authors
        };
        // Our operation on Carol's branch is already unreachable.
        let before = missing();
        assert_eq!(before, BTreeSet::from([*local]));
        let removed = repo.clean(local).unwrap();
        assert!(removed.contains(eve.public_key()));
        assert_eq!(missing(), before);
    }

    #[test]
    fn foreign_entries_are_not_part_of_the_object() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let b = issues
            .create(cob::Title::new("B").unwrap(), "B", &[], &[], [])
            .unwrap()
            .id;
        let mallory = SigningKey::mock(!1);

        // Mallory points her ref for A at the tip of B.
        write_cob_ref(&repo, &mallory, &a, *b);

        let object = cob::get::<Issue, _>(&*repo, &TYPENAME, &a)
            .unwrap()
            .unwrap();
        assert_eq!(object.history.len(), 1);
        assert_eq!(object.history.tips(), BTreeSet::from([*a]));
    }

    #[test]
    fn honest_update_does_not_build_on_a_foreign_tip() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let b = issues
            .create(cob::Title::new("B").unwrap(), "B", &[], &[], [])
            .unwrap()
            .id;
        let mallory = SigningKey::mock(!1);

        // Mallory points her ref for A at the tip of B, then Maya closes A.
        write_cob_ref(&repo, &mallory, &a, *b);
        let closed = issues
            .get_mut(&a)
            .unwrap()
            .lifecycle(State::Closed {
                reason: CloseReason::Other,
            })
            .unwrap();

        let entry = repo.load(closed).unwrap();
        assert_eq!(entry.parents, vec![*a]);
    }

    #[test]
    fn entry_with_an_unapplied_parent_is_not_applied() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let b = issues
            .create(cob::Title::new("B").unwrap(), "B", &[], &[], [])
            .unwrap()
            .id;
        let mallory = SigningKey::mock(!1);

        // Maya's close of A, written with the tip of B as an extra parent.
        let closed = store_entry(&repo, &node.signer, vec![*a, *b], close());
        // Mallory points her ref for B at it.
        write_cob_ref(&repo, &mallory, &b, closed);

        let issue = issues.get(&b).unwrap().unwrap();
        assert_eq!(issue.state(), &State::Open);
    }

    #[test]
    fn entry_with_parents_cannot_be_an_object_root() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let mallory = SigningKey::mock(!1);

        // Maya's comment on A, which Mallory then publishes as the root of a new issue.
        let comment = store_entry(
            &repo,
            &node.signer,
            vec![*a],
            Action::Comment {
                body: String::from("Hello"),
                reply_to: None,
                embeds: vec![],
            },
        );
        let ghost = IssueId::from(comment);
        write_cob_ref(&repo, &mallory, &ghost, comment);

        assert!(!matches!(issues.get(&ghost), Ok(Some(_))));
        let listed = issues
            .list()
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn disconnected_invalid_entry_is_not_adopted_by_an_update() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let mallory = SigningKey::mock(!1);

        // Mallory's unauthorized close of A, with no COB parents, under her own ref for A.
        let invalid = store_entry(&repo, &mallory, vec![], close());
        write_cob_ref(&repo, &mallory, &a, invalid);

        let reply = issues
            .get_mut(&a)
            .unwrap()
            .comment("Reply", *a, vec![])
            .unwrap();

        let entry = repo.load(reply).unwrap();
        assert_eq!(entry.parents, vec![*a]);
        assert_eq!(issues.get(&a).unwrap().unwrap().state(), &State::Open);
    }

    #[test]
    fn entry_with_only_an_unloadable_parent_is_not_adopted_by_an_update() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;
        let mallory = SigningKey::mock(!1);

        // Mallory's entry whose only parent is not a COB entry, under her own ref for A.
        let orphan = store_entry(&repo, &mallory, vec![plain_commit(&repo)], close());
        write_cob_ref(&repo, &mallory, &a, orphan);

        let reply = issues
            .get_mut(&a)
            .unwrap()
            .comment("Reply", *a, vec![])
            .unwrap();

        let entry = repo.load(reply).unwrap();
        assert_eq!(entry.parents, vec![*a]);
    }

    /// Point `mallory`'s ref for `issue` at a blob instead of a commit.
    fn write_non_commit_cob_ref(repo: &storage::git::Repository, issue: &IssueId) {
        let mallory = SigningKey::mock(!1);
        let blob = repo.backend.blob(b"not a commit").unwrap();
        let name =
            crate::git::refs::storage::cob_with_namespace(mallory.public_key(), &TYPENAME, issue);

        repo.backend
            .reference(name.as_str(), blob, true, "mallory")
            .unwrap();
    }

    #[test]
    fn issue_get_ignores_non_commit_ref() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();
        let id = issue.id;

        write_non_commit_cob_ref(&repo, &id);

        let issue = issues.get(&id).unwrap().unwrap();
        assert_eq!(issue.title(), "My first issue");
    }

    #[test]
    fn issue_list_ignores_non_commit_ref() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();
        let id = issue.id;

        write_non_commit_cob_ref(&repo, &id);

        let listed = issues
            .list()
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed.first().unwrap().id, id);
    }

    #[test]
    fn issue_get_with_only_non_commit_ref_is_not_found() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();
        let id = issue.id;

        let own =
            crate::git::refs::storage::cob_with_namespace(node.signer.public_key(), &TYPENAME, &id);
        repo.backend
            .find_reference(own.as_str())
            .unwrap()
            .delete()
            .unwrap();
        write_non_commit_cob_ref(&repo, &id);

        assert!(issues.get(&id).unwrap().is_none());
    }

    /// Entries written before the `Rad-Related` trailer have code commits as parents.
    /// Such a parent is not a COB parent, and the entry applies.
    #[test]
    fn entry_with_an_unloadable_parent_is_applied() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let a = issues
            .create(cob::Title::new("A").unwrap(), "A", &[], &[], [])
            .unwrap()
            .id;

        // Maya's comment on A, with a parent that is not a COB entry.
        let comment = store_entry(
            &repo,
            &node.signer,
            vec![*a, plain_commit(&repo)],
            Action::Comment {
                body: String::from("Hello"),
                reply_to: Some(*a),
                embeds: vec![],
            },
        );
        write_cob_ref(&repo, &node.signer, &a, comment);

        let issue = issues.get(&a).unwrap().unwrap();
        assert_eq!(issue.comments().count(), 2);
    }

    /// A root written before the `Rad-Related` trailer has code commits as parents.
    #[test]
    fn root_with_unloadable_parents_loads() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let root = store_entry(
            &repo,
            &node.signer,
            vec![plain_commit(&repo), plain_commit(&repo)],
            Action::Comment {
                body: String::from("Hello"),
                reply_to: None,
                embeds: vec![],
            },
        );
        let id = IssueId::from(root);
        write_cob_ref(&repo, &node.signer, &id, root);

        let issue = issues.get(&id).unwrap().unwrap();
        assert_eq!(issue.comments().count(), 1);
        let reply = issues
            .get_mut(&id)
            .unwrap()
            .comment("Reply", root, vec![])
            .unwrap();
        assert_eq!(repo.load(reply).unwrap().parents, vec![root]);
    }

    #[test]
    fn embeds() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let content1 = repo.backend.blob(b"<html>Hello World!</html>").unwrap();
        let content2 = repo.backend.blob(b"<html>Hello Radicle!</html>").unwrap();
        let content3 = repo.backend.blob(b"body { color: red }").unwrap();

        let embed1 = Embed {
            name: String::from("example.html"),
            content: Uri::from(Oid::from(content1)),
        };
        let embed2 = Embed {
            name: String::from("style.css"),
            content: Uri::from(Oid::from(content2)),
        };
        let embed3 = Embed {
            name: String::from("bin"),
            content: Uri::from(Oid::from(content3)),
        };
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [embed1.clone(), embed2.clone()],
            )
            .unwrap();

        issue
            .comment("Here's a binary file", *issue.id, [embed3.clone()])
            .unwrap();

        issue.reload().unwrap();

        let (_, c0) = issue.thread().comments().next().unwrap();
        let (_, c1) = issue.thread().comments().next_back().unwrap();

        let [e1, e2] = c0.embeds() else {
            panic!("expected two embeds")
        };
        let e3 = c1.embeds().first().unwrap();

        let b1 = Oid::try_from(&e1.content).unwrap();
        let b2 = Oid::try_from(&e2.content).unwrap();
        let b3 = Oid::try_from(&e3.content).unwrap();

        assert_eq!(b1, Oid::try_from(&embed1.content).unwrap());
        assert_eq!(b2, Oid::try_from(&embed2.content).unwrap());
        assert_eq!(b3, Oid::try_from(&embed3.content).unwrap());
    }

    #[test]
    fn embeds_edit() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();

        let content1 = repo.backend.blob(b"<html>Hello World!</html>").unwrap();
        let content1_edited = repo.backend.blob(b"<html>Hello Radicle!</html>").unwrap();
        let content2 = repo.backend.blob(b"body { color: red }").unwrap();

        let embed1 = Embed {
            name: String::from("example.html"),
            content: Uri::from(Oid::from(content1)),
        };
        let embed1_edited = Embed {
            name: String::from("style.css"),
            content: Uri::from(Oid::from(content1_edited)),
        };
        let embed2 = Embed {
            name: String::from("bin"),
            content: Uri::from(Oid::from(content2)),
        };
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [embed1, embed2],
            )
            .unwrap();

        issue.reload().unwrap();
        issue
            .edit_description("My first issue", [embed1_edited.clone()])
            .unwrap();
        issue.reload().unwrap();

        let (_, c0) = issue.thread().comments().next().unwrap();

        assert_eq!(c0.embeds().len(), 1);

        let e1 = c0.embeds().first().unwrap();
        let b1 = Oid::try_from(&e1.content).unwrap();

        assert_eq!(e1.content, embed1_edited.content);
        assert_eq!(b1, Oid::try_from(&embed1_edited.content).unwrap());
    }

    #[test]
    fn invalid_actions() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();
        let missing = arbitrary::oid(repo.object_format());

        issue.comment("Invalid", missing, []).unwrap_err();
        assert_eq!(issue.comments().count(), 1);
        issue.reload().unwrap();
        assert_eq!(issue.comments().count(), 1);

        let cob = cob::get::<Issue, _>(&*repo, Issue::type_name(), issue.id())
            .unwrap()
            .unwrap();

        assert_eq!(cob.history().len(), 1);
        assert_eq!(
            cob.history().tips().into_iter().collect::<Vec<_>>(),
            vec![*issue.id]
        );
    }

    #[test]
    fn invalid_tx() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();
        let missing = arbitrary::oid(repo.object_format());

        // An invalid comment which points to a missing parent.
        // Even creating it via a transaction will trigger an error.
        let mut tx = Transaction::<Issue, _>::default();
        tx.comment("Invalid comment", missing, vec![]).unwrap();
        tx.commit("Add comment", issue.id, &mut issue.store.raw)
            .unwrap_err();

        issue.reload().unwrap();
        assert_eq!(issue.comments().count(), 1);
    }

    #[test]
    fn invalid_tx_reference() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        // Comments require references, so adding two of them to the same transaction errors.
        let mut tx: Transaction<Issue, crate::storage::git::Repository> =
            Transaction::<Issue, _>::default();
        tx.comment("First reply", *issue.id, vec![]).unwrap();
        let err = tx.comment("Second reply", *issue.id, vec![]).unwrap_err();
        assert_matches!(err, cob::store::Error::ClashingIdentifiers(_, _));
    }

    #[test]
    fn invalid_cob() {
        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let eve = SigningKey::mock(126);
        let identity = repo.identity().unwrap().head();
        let missing = arbitrary::oid(repo.object_format());
        let type_name = Issue::type_name().clone();
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let mut issue = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap();

        // Initially, there is one node in the DAG.
        let cob = cob::get::<NonEmpty<cob::Entry>, _>(&*repo, &type_name, issue.id())
            .unwrap()
            .unwrap();

        assert_eq!(cob.history.len(), 1);
        assert_eq!(cob.object.len(), 1);

        // We have a valid issue. Now we're going to add an invalid action to it, by bypassing
        // the COB API. We do this using a different key, so that valid actions by
        // our issue author don't overwrite the invalid action, since there is
        // only one ref per COB per user.
        let action = Action::CommentRedact { id: missing };
        let action = cob::store::encoding::encode(action).unwrap();
        let contents = NonEmpty::new(action);
        let invalid = repo
            .store(
                Some(identity),
                vec![],
                &eve,
                cob::change::Template::new(
                    type_name.clone(),
                    Default::default(),
                    vec![*issue.id],
                    String::from("Add invalid operation"),
                    vec![],
                    contents.clone(),
                ),
            )
            .unwrap();

        repo.update(eve.public_key(), &type_name, &issue.id, &invalid.id)
            .unwrap();

        // If we fetch the COB with its history, *without* trying to interpret it as an issue,
        // we'll see that all entries, including the invalid one are there.
        let cob = cob::get::<NonEmpty<cob::Entry>, _>(&*repo, &type_name, issue.id())
            .unwrap()
            .unwrap();

        assert_eq!(cob.history.len(), 2);
        assert_eq!(cob.object.len(), 2);
        assert_eq!(cob.object.last().contents(), &contents);

        // However, if we try to fetch it as an *issue*, the invalid comment is pruned.
        let cob = cob::get::<Issue, _>(&*repo, &type_name, issue.id())
            .unwrap()
            .unwrap();
        assert_eq!(cob.history.len(), 1);
        assert_eq!(cob.object.comments().count(), 1);
        assert!(cob.object.comment(&issue.id).is_some());

        // Additionally, when adding a *valid* comment, it does not build upon the bad operation.
        issue.reload().unwrap();
        issue.comment("Valid comment", *issue.id, vec![]).unwrap();
        issue.reload().unwrap();
        assert_eq!(issue.comments().count(), 2);
        assert_eq!(issue.thread.timeline().count(), 2);
        assert_eq!(issue.comments().last().unwrap().1.body(), "Valid comment");

        // The actual DAG contains 3 nodes, but only 2 were loaded as an issue.
        let cob = cob::get::<NonEmpty<cob::Entry>, _>(&*repo, &type_name, issue.id())
            .unwrap()
            .unwrap();

        assert_eq!(cob.history.len(), 3);
        assert_eq!(cob.object.len(), 3);

        let mut eve_issues = Cache::no_cache(&*repo, &eve).unwrap();
        let mut eve_issue = eve_issues.get_mut(issue.id()).unwrap();

        // If Eve now writes a valid comment via the `IssueMut` type, it will overwrite her invalid
        // one, since it won't be loaded as a tip.
        eve_issue
            .comment("Eve's comment", *issue.id, vec![])
            .unwrap();

        let cob = cob::get::<NonEmpty<cob::Entry>, _>(&*repo, &type_name, issue.id())
            .unwrap()
            .unwrap();

        // There are three nodes still, but they are all valid comments.
        // The invalid comment of Eve was replaced with a valid one.
        assert_eq!(eve_issue.comments().count(), 3);
        assert_eq!(cob.history.len(), 3);
        assert_eq!(cob.object.len(), 3);
    }

    #[test]
    fn test_issue_forged_identity_resource() {
        use crate::cob::test::SignerOpExt as _;

        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let eve = SigningKey::mock(31);
        let mut issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let id = issues
            .create(
                cob::Title::new("My first issue").unwrap(),
                "Blah blah blah.",
                &[],
                &[],
                [],
            )
            .unwrap()
            .id;
        let label = Action::Label {
            labels: BTreeSet::from([Label::new("bug").unwrap()]),
        };

        // Eve is not a delegate, so the real identity does not allow the action.
        let identity = repo.identity_head().unwrap();
        cob::test::store_change::<Issue>(&repo, &eve, identity, &id, &label);
        let issue = issues.get(&id).unwrap().unwrap();
        assert_eq!(issue.labels().count(), 0);

        // A forged identity document that names Eve as a delegate must not
        // allow the action either.
        let mut doc = repo.identity_doc().unwrap().doc.edit();
        doc.delegate(eve.did());
        let forged = cob::test::forge_identity(repo.raw(), &doc.verified().unwrap());
        cob::test::store_change::<Issue>(&repo, &eve, forged, &id, &label);
        let issue = issues.get(&id).unwrap().unwrap();
        assert_eq!(issue.labels().count(), 0);
    }

    #[test]
    fn issue_cites_rejected_identity_revision() {
        use crate::cob::identity::Identity;
        use crate::cob::test::SignerOpExt as _;
        use crate::storage::WriteRepository as _;

        let test::setup::NodeWithRepo { node, repo, .. } = test::setup::NodeWithRepo::default();
        let bob = SigningKey::mock(32);
        let carol = SigningKey::mock(33);
        let eve = SigningKey::mock(31);
        let title = cob::Title::new("Identity update").unwrap();
        let mut alice_identity = Identity::load_mut(&*repo, &node.signer).unwrap();

        // R1: Alice adds Bob and Carol, after which two votes are needed.
        let mut doc = alice_identity.doc().clone().edit();
        doc.delegate(bob.did());
        doc.delegate(carol.did());
        doc.threshold = 2;
        let r1 = alice_identity
            .update(title.clone(), "", &doc.clone().verified().unwrap())
            .unwrap();

        // R2: Alice proposes adding Eve, and R3 on top of it.
        let mut doc_r2 = doc.clone();
        doc_r2.delegate(eve.did());
        let r2 = alice_identity
            .update(title.clone(), "", &doc_r2.clone().verified().unwrap())
            .unwrap();
        let mut doc_r3 = doc_r2;
        doc_r3.visibility = crate::identity::Visibility::private([]);
        let r3 = alice_identity
            .transaction("Propose revision", |tx, repo| {
                *tx = cob::store::Transaction::new_revision(
                    title.clone(),
                    "",
                    &doc_r3.verified().unwrap(),
                    Some(r2),
                    repo,
                    &node.signer,
                )?;
                Ok(())
            })
            .unwrap();

        // R4: Bob proposes a sibling of R2, and Carol accepts it.
        // R2 is now rejected by its sibling, and R3 by its parent.
        let mut doc_r4 = doc;
        doc_r4.visibility = crate::identity::Visibility::private([]);
        let r4 = Identity::load_mut(&*repo, &bob)
            .unwrap()
            .update(title, "", &doc_r4.verified().unwrap())
            .unwrap();
        let mut carol_identity = Identity::load_mut(&*repo, &carol).unwrap();
        carol_identity.accept(&r4).unwrap();
        repo.set_identity_head_to(carol_identity.current).unwrap();

        assert_eq!(carol_identity.current, r4);
        assert!(carol_identity.revision(&r1).unwrap().is_accepted());
        assert!(!carol_identity.revision(&r2).unwrap().is_accepted());
        assert!(!carol_identity.revision(&r3).unwrap().is_accepted());

        // Eve opens an issue citing R3, like a client whose `rad/id` was at R3.
        let id = cob::test::store_root::<Issue, _>(
            &repo,
            &eve,
            r3,
            [
                Action::Comment {
                    body: "Blah blah blah.".to_owned(),
                    reply_to: None,
                    embeds: vec![],
                },
                Action::Edit {
                    title: cob::Title::new("My first issue").unwrap(),
                },
            ],
        );
        let issues = Cache::no_cache(&*repo, &node.signer).unwrap();
        let issue = issues.get(&id).unwrap().expect("issue citing R3 must load");
        assert_eq!(issue.title(), "My first issue");

        // R3 grants nothing: rights come from R1, where Eve is not a delegate.
        let label = Action::Label {
            labels: BTreeSet::from([Label::new("bug").unwrap()]),
        };
        cob::test::store_change::<Issue>(&repo, &eve, r3, &id, &label);
        let issue = issues.get(&id).unwrap().unwrap();
        assert_eq!(issue.labels().count(), 0);

        // Alice is a delegate in R1, so her label citing R3 is allowed.
        cob::test::store_change::<Issue>(&repo, &node.signer, r3, &id, &label);
        let issue = issues.get(&id).unwrap().unwrap();
        assert_eq!(issue.labels().count(), 1);
    }
}
