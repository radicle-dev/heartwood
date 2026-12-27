#![deny(clippy::unwrap_used)]
pub mod cob;
pub mod transport;

pub mod temp;
use radicle_oid::ObjectFormat;
pub use temp::TempRepository;

use std::cell::{Cell, Ref as CellRef, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::{fs, io};

use crate::cob::identity::TYPENAME as IDENTITY_TYPENAME;
use crate::cob::object::{self, collaboration::get_from_objects_with_reachability};
use crate::cob::{Address, ObjectId, TypedId, error, store};
use crate::git::raw::ErrorExt as _;
use crate::identity::doc::{DocError, GetPayload as _};
use crate::identity::{Doc, DocAt, RepoId};
use crate::identity::{Identity, Project};
use crate::storage::refs::{FeatureLevel, Refs, SignedRefs};
use crate::storage::{
    IdentityDocError, IdentityLookup, ReadRepository, ReadStorage, Remote, Remotes, Repositories,
    RepositoryInfo, SignRepository, WriteRepository, WriteStorage,
};
use crate::storage::{SignedRefsInfo, refs};
use crate::{git, git::Oid, node};

use crate::git::RefError;
use crate::git::UserInfo;
use crate::git::fmt::{Qualified, RefString, refspec, refspec::PatternStr, refspec::PatternString};
pub use crate::storage::{Error, RepositoryError};

use super::refs::{RefsAt, sigrefs};
use super::{RemoteId, RemoteRepository, ValidateRepository};

pub static NAMESPACES_GLOB: LazyLock<PatternString> =
    LazyLock::new(|| git::fmt::pattern!("refs/namespaces/*"));
pub static SIGREFS_GLOB: LazyLock<refspec::PatternString> =
    LazyLock::new(|| git::fmt::pattern!("refs/namespaces/*/rad/sigrefs"));
pub static CANONICAL_IDENTITY: LazyLock<git::fmt::Qualified> = LazyLock::new(|| {
    git::fmt::Qualified::from_components(
        git::fmt::component!("rad"),
        git::fmt::component!("id"),
        None,
    )
});

/// A parsed Git reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub oid: crate::git::Oid,
    pub name: RefString,
    pub namespace: Option<RemoteId>,
}

impl TryFrom<git::raw::Reference<'_>> for Ref {
    type Error = RefError;

    fn try_from(r: git::raw::Reference) -> Result<Self, Self::Error> {
        let name = r
            .name()
            .map_err(|source| RefError::InvalidName { source })?;
        let (namespace, name) = match git::parse_ref_namespaced::<RemoteId>(name) {
            Ok((namespace, refname)) => (Some(namespace), refname.to_ref_string()),
            Err(RefError::MissingNamespace(refname)) => (None, refname),
            Err(err) => return Err(err),
        };
        let oid = r.resolve()?.target().ok_or(RefError::NoTarget)?;

        Ok(Self {
            namespace,
            name,
            oid: oid.into(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Storage {
    path: PathBuf,
    info: UserInfo,
}

impl ReadStorage for Storage {
    type Repository = Repository;

    fn info(&self) -> &UserInfo {
        &self.info
    }

    fn path(&self) -> &Path {
        self.path.as_path()
    }

    fn path_of(&self, rid: &RepoId) -> PathBuf {
        paths::repository(&self, rid)
    }

    fn contains(&self, rid: &RepoId) -> Result<bool, RepositoryError> {
        if paths::repository(&self, rid).exists() {
            let _ = self.repository(*rid)?.head()?;
            return Ok(true);
        }
        Ok(false)
    }

    fn repository(&self, rid: RepoId) -> Result<Self::Repository, RepositoryError> {
        Repository::open(paths::repository(self, &rid), rid)
    }

    fn repositories(&self) -> Result<Repositories, Error> {
        let mut repos = Repositories::default();

        for result in fs::read_dir(&self.path)? {
            let path = result?;

            // Skip non-directories.
            if !path.file_type()?.is_dir() {
                continue;
            }
            // Skip hidden files.
            if path.file_name().to_string_lossy().starts_with('.') {
                continue;
            }

            if let Some(ext) = path.path().extension().and_then(|s| s.to_str()) {
                if ext == TempRepository::EXT {
                    // Skip temporary repositories
                    log::debug!(target: "storage", "Skipping temporary repository at '{}'", path.path().display());
                    continue;
                } else if "lock" == ext {
                    // In previous versions, the extension ".lock" was used for temporary repositories.
                    // This is to handle those names in a backward-compatible way.
                    log::debug!(target: "storage", "Skipping locked repository at '{}'", path.path().display());
                    continue;
                } else {
                    log::warn!(target: "storage", "Found path '{}' with unexpected extension '{ext}'", path.path().display());
                }
            }

            let rid = match RepoId::try_from(path.file_name()) {
                Ok(rid) => rid,
                #[cfg(not(feature = "unstable-sha256"))]
                Err(crate::identity::IdError::Length { actual: 32 }) => continue,
                Err(_) => return Err(Error::InvalidId(path.file_name())),
            };

            let repo = match self.repository(rid) {
                Ok(repo) => repo,
                Err(e) => {
                    log::warn!(target: "storage", "Repository {rid} is invalid: {e}");
                    continue;
                }
            };
            let doc = match repo.identity_doc() {
                Ok(doc) => doc.into(),
                Err(e) => {
                    log::warn!(target: "storage", "Repository {rid} is invalid: looking up doc: {e}");
                    if e.is_missing_namespaces()
                        || matches!(e, IdentityDocError::UnacceptedRevision(_))
                    {
                        repos.broken.push(rid);
                    }
                    continue;
                }
            };

            // For performance reasons, we don't do a full repository check here.
            let head = match repo.head() {
                Ok((_, head)) => Some(head),
                Err(e) => {
                    log::debug!(target: "storage", "Repository {rid} is invalid: looking up head: {e}");
                    None
                }
            };
            // Nb. This will be `None` if they were not found.
            let refs = SignedRefsInfo::new(refs::SignedRefs::load(self.info.key, &repo))
                .map_err(|err| Error::from(refs::Error::from(err)))?;

            let synced_at = match &refs {
                SignedRefsInfo::Some(refs) => Some(node::SyncedAt::new(refs.at, &repo)?),
                SignedRefsInfo::None | SignedRefsInfo::NeedsMigration => None,
            };

            repos.infos.push(RepositoryInfo {
                rid,
                head,
                doc,
                refs,
                synced_at,
            });
        }
        Ok(repos)
    }
}

impl WriteStorage for Storage {
    type RepositoryMut = Repository;

    fn repository_mut(&self, rid: RepoId) -> Result<Self::RepositoryMut, RepositoryError> {
        Repository::open(paths::repository(self, &rid), rid)
    }

    fn create(&self, rid: RepoId) -> Result<Self::RepositoryMut, Error> {
        Repository::create(paths::repository(self, &rid), rid, &self.info)
    }

    fn clean(&self, rid: RepoId) -> Result<Vec<RemoteId>, RepositoryError> {
        let repo = self.repository(rid)?;
        // N.b. we remove the repository if the `local` peer has no
        // `rad/sigrefs`. There's no risk of them corrupting data.
        let has_sigrefs = SignedRefs::load(self.info.key, &repo)
            .map_err(|err| RepositoryError::from(refs::Error::from(err)))?
            .is_some();
        if has_sigrefs {
            repo.clean(&self.info.key)
        } else {
            let remotes = repo.remote_ids()?.collect::<Result<_, _>>()?;
            repo.remove()?;
            Ok(remotes)
        }
    }
}

impl Storage {
    /// Open a new storage instance and load its inventory.
    pub fn open<P: AsRef<Path>>(path: P, info: UserInfo) -> Result<Self, Error> {
        let path = path.as_ref().to_path_buf();

        match fs::create_dir_all(&path) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(Error::Io(err)),
            Ok(()) => {}
        }
        Ok(Self { path, info })
    }

    /// Create a [`Repository`] in a temporary directory.
    ///
    /// This is used to prevent other processes accessing it during
    /// initialization. Usually, callers will want to move the repository
    /// to its destination after initialization in the temporary location.
    pub fn temporary_repository(&self, rid: RepoId) -> Result<TempRepository, RepositoryError> {
        if self.contains(&rid)? {
            return Err(Error::Io(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("refusing to create temporary repository for {rid}"),
            ))
            .into());
        }
        TempRepository::new(self.path(), rid, &self.info)
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    pub fn repositories_by_id<'a, I>(
        &self,
        rids: I,
    ) -> impl Iterator<Item = Result<RepositoryInfo, RepositoryError>> + use<'_, 'a, I>
    where
        I: Iterator<Item = &'a RepoId>,
    {
        rids.map(|rid| {
            let repo = self.repository(*rid)?;
            let head = repo.head().ok().map(|(_, head)| head);

            let refs = SignedRefsInfo::new(refs::SignedRefs::load(self.info.key, &repo))
                .map_err(|err| Error::from(refs::Error::from(err)))?;

            let synced_at = match &refs {
                SignedRefsInfo::Some(refs) => Some(node::SyncedAt::new(refs.at, &repo)?),
                SignedRefsInfo::None | SignedRefsInfo::NeedsMigration => None,
            };

            Ok(RepositoryInfo {
                rid: *rid,
                head,
                doc: repo.identity_doc()?.into(),
                refs,
                synced_at,
            })
        })
    }

    pub fn inspect(&self) -> Result<(), RepositoryError> {
        for r in self.repositories()?.infos {
            let rid = r.rid;
            let repo = self.repository(rid)?;

            for r in repo.raw().references()? {
                let r = r?;
                let name = r.name().map_err(|_| Error::InvalidRef)?;
                let oid = r.resolve()?.target().ok_or(Error::InvalidRef)?;

                println!("{} {oid} {name}", rid.urn());
            }
        }
        Ok(())
    }
}

/// Git implementation of [`WriteRepository`] using the `git2` crate.
pub struct Repository {
    /// The repository identifier (RID).
    pub id: RepoId,
    /// The backing Git repository.
    pub backend: git::raw::Repository,
    /// A cache of the evaluated identity.
    cached_identity: RefCell<Option<CachedIdentity>>,
    /// The root of the last resolved `rad/id` commit.
    cached_identity_root: Cell<Option<CachedIdentityRoot>>,
}

#[derive(Clone, Copy)]
struct CachedIdentityRoot {
    /// The commit referenced by `rad/id` when the root was resolved.
    head: Oid,
    /// The root commit of that identity history.
    root: Oid,
}

struct CachedIdentity {
    root: ObjectId,
    tips: BTreeMap<RefString, Oid>,
    /// The actual evaluated identity being cached.
    identity: Arc<Identity>,
}

impl AsRef<Repository> for Repository {
    fn as_ref(&self) -> &Repository {
        self
    }
}

impl git::canonical::effects::Ancestry for Repository {
    fn graph_ahead_behind(
        &self,
        commit: Oid,
        upstream: Oid,
    ) -> Result<git::canonical::GraphAheadBehind, git::canonical::effects::GraphDescendant> {
        git::canonical::effects::Ancestry::graph_ahead_behind(&self.backend, commit, upstream)
    }
}

impl git::canonical::effects::FindMergeBase for Repository {
    fn merge_base(
        &self,
        a: Oid,
        b: Oid,
    ) -> Result<git::canonical::MergeBase, git::canonical::effects::MergeBaseError> {
        git::canonical::effects::FindMergeBase::merge_base(&self.backend, a, b)
    }
}

impl git::canonical::effects::FindObjects for Repository {
    fn find_objects<'a, 'b, I>(
        &self,
        refname: &Qualified<'a>,
        dids: I,
    ) -> Result<git::canonical::FoundObjects, git::canonical::effects::FindObjectsError>
    where
        I: Iterator<Item = &'b crate::prelude::Did>,
    {
        git::canonical::effects::FindObjects::find_objects(&self.backend, refname, dids)
    }
}

/// A set of [`Validation`] errors that a caller **must use**.
#[must_use]
#[derive(Debug, Default)]
pub struct Validations(pub Vec<Validation>);

impl Validations {
    pub fn append(&mut self, vs: &mut Self) {
        self.0.append(&mut vs.0)
    }
}

impl IntoIterator for Validations {
    type Item = Validation;
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl Deref for Validations {
    type Target = Vec<Validation>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Validations {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Validation errors that can occur when verifying the layout of the
/// storage. These errors include checking the validity of the
/// `rad/sigrefs` contents and the identity of the repository.
#[derive(Debug, Error)]
pub enum Validation {
    #[error("found unsigned ref `{0}`")]
    UnsignedRef(RefString),
    #[error("expected `refs/namespaces/{remote}/{refname}` at {expected} but found {actual}")]
    MismatchedRef {
        remote: RemoteId,
        refname: RefString,
        expected: Oid,
        actual: Oid,
    },
    #[error(
        "rejecting signed refs from {remote}: non-fast-forward `{refname}` ({current} -> {received})"
    )]
    NonFastForwardCob {
        remote: RemoteId,
        refname: RefString,
        current: Oid,
        received: Oid,
    },
    #[error("missing `refs/namespaces/{remote}/{refname}`")]
    MissingRef {
        remote: RemoteId,
        refname: RefString,
    },
    #[error("missing `refs/namespaces/{0}/refs/rad/sigrefs`")]
    MissingRadSigRefs(RemoteId),
    #[error("failed to read `refs/namespaces/{remote}/refs/rad/sigrefs`: {source}")]
    Read {
        remote: RemoteId,
        #[source]
        source: crate::storage::refs::sigrefs::read::error::Read,
    },
    #[error(
        "rejecting `refs/namespaces/{remote}/refs/rad/sigrefs` on feature level '{actual}', below required minimum '{minimum}'"
    )]
    InsufficientFeatureLevel {
        remote: RemoteId,
        actual: FeatureLevel,
        minimum: FeatureLevel,
    },
}

impl Repository {
    /// Resolve a local reference to its final qualified name and object ID.
    /// If it is absent, compute the canonical reference without writing it.
    pub fn resolve_ref(
        &self,
        name: &RefString,
    ) -> Result<(Qualified<'static>, Oid), RepositoryError> {
        let local = self
            .backend
            .find_reference(name.as_str())
            .and_then(|r| r.resolve());
        match local {
            Ok(reference) => match git::refs::qualified_from(&reference) {
                Ok((name, oid)) => return Ok((name.to_owned(), oid)),
                // A detached HEAD has no qualified branch name.
                Err(RefError::Unqualified(_)) if name.as_str() == "HEAD" => {}
                Err(err) => return Err(Error::from(err).into()),
            },
            Err(err) if err.is_not_found() => {}
            Err(err) => return Err(err.into()),
        }
        self.canonical_ref(name)
    }

    /// Compute the canonical target and object ID without consulting local
    /// top-level references. Resolve symbolic names through the identity
    /// document before evaluating the rule for the final reference.
    pub fn canonical_ref(
        &self,
        name: &RefString,
    ) -> Result<(Qualified<'static>, Oid), RepositoryError> {
        let refs = self.identity_doc()?.canonical_refs()?;
        let target = refs
            .symbolic()
            .resolve(name)
            .cloned()
            .or_else(|| Qualified::from_refstr(name.clone()))
            .ok_or_else(|| RepositoryError::MissingRefRule(name.clone()))?;
        let quorum = refs
            .rules()
            .canonical(target, self)
            .ok_or_else(|| RepositoryError::MissingRefRule(name.clone()))?
            .find_objects()?
            .quorum()?;

        Ok((quorum.refname, quorum.object.id()))
    }

    fn commit_refs(&self, input: &[u8], message: &str) -> io::Result<()> {
        use std::io::Write as _;
        use std::process::Stdio;

        // In particular, do not inherit GIT_DIR from git-remote-rad.
        let mut child = git::command(Some(self.path()))?
            .env_clear()
            .envs(std::env::vars_os().filter(|(key, _)| key == "PATH" || key == "SystemRoot"))
            .args(["update-ref", "--stdin", "--no-deref", "-m", message])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;

        // With an explicit start, EOF before commit aborts a partial write.
        let mut stdin = child.stdin.take().expect("piped stdin");
        let written = stdin
            .write_all(b"start\n")
            .and_then(|()| stdin.write_all(input))
            .and_then(|()| stdin.write_all(b"commit\n"));
        drop(stdin);
        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "git update-ref failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        written
    }

    /// Open an existing repository.
    pub fn open<P: AsRef<Path>>(path: P, id: RepoId) -> Result<Self, RepositoryError> {
        let backend = git::raw::Repository::open_ext(
            path.as_ref(),
            git::raw::RepositoryOpenFlags::empty()
                | git::raw::RepositoryOpenFlags::BARE
                | git::raw::RepositoryOpenFlags::NO_DOTGIT
                | git::raw::RepositoryOpenFlags::NO_SEARCH,
            &[] as &[&std::ffi::OsStr],
        )?;

        if backend.object_format() != id.object_format().into() {
            return Err(RepositoryError::ObjectFormat {
                rid: id,
                actual: backend.object_format(),
            });
        }

        Ok(Self {
            id,
            backend,
            cached_identity: RefCell::default(),
            cached_identity_root: Cell::default(),
        })
    }

    /// Create a new repository.
    pub fn create<P: AsRef<Path>>(path: P, id: RepoId, info: &UserInfo) -> Result<Self, Error> {
        let opts = {
            let mut opts = git::raw::RepositoryInitOptions::new();

            opts.bare(true).no_reinit(true).external_template(false);

            opts.object_format(id.object_format().into());

            opts
        };

        let backend = git::raw::Repository::init_opts(&path, &opts)?;

        {
            // Even though `external_template(false)` is called above,
            // libgit2 places stub files in the repository:
            // https://github.com/libgit2/libgit2/blob/ca225744b992bf2bf24e9a2eb357ddef78179667/src/libgit2/repo_template.h#L50-L54
            // This is helpful for a "normal" repository, directly interacted
            // with by a human, but not necessary for our use case.
            // Attempt to remove these files, but ignore any errors.
            // An alternative solution would be to define our own template,
            // but distributing that template is way more complex than
            // deleting a handful of files.
            let _ = fs::remove_dir_all(path.as_ref().join("hooks"));
            let _ = fs::remove_dir_all(path.as_ref().join("info"));
            let _ = fs::remove_file(path.as_ref().join("description"));
        }

        let mut config = backend.config()?;

        config.set_str("user.name", &info.name())?;
        config.set_str("user.email", &info.email())?;

        Ok(Self {
            id,
            backend,
            cached_identity: RefCell::default(),
            cached_identity_root: Cell::default(),
        })
    }

    fn cached_identity(
        &self,
        context: &mut IdentityLookup,
    ) -> Result<Arc<Identity>, RepositoryError> {
        if let Some(cached) = self.cached_identity.borrow().as_ref()
            && context.checked.ptr_eq(&Arc::downgrade(&cached.identity))
        {
            return Ok(Arc::clone(&cached.identity));
        }

        let root = self.identity_root()?.into();
        let identity = self.cached_identity_from(&root)?;
        context.checked = Arc::downgrade(&identity);
        Ok(Arc::clone(&identity))
    }

    fn cached_identity_from(
        &self,
        root: &ObjectId,
    ) -> Result<CellRef<'_, Arc<Identity>>, store::Error> {
        // Another handle or process may have changed the refs. Evaluate exactly
        // this snapshot of the refs, so the cache key matches the evaluation.
        let refs = object::Storage::objects(self, &IDENTITY_TYPENAME, root)
            .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;
        let tips = refs.iter().map(|r| (r.name.clone(), r.target.id)).collect();
        let mut cached = self.cached_identity.borrow();

        if !cached
            .as_ref()
            .is_some_and(|cached| cached.root == *root && cached.tips == tips)
        {
            drop(cached);

            let identity =
                get_from_objects_with_reachability(self, &IDENTITY_TYPENAME, root, &refs)?
                    .into_object()?
                    .ok_or_else(|| store::Error::NotFound(IDENTITY_TYPENAME.clone(), *root))?
                    .object;

            *self.cached_identity.borrow_mut() = Some(CachedIdentity {
                root: *root,
                tips,
                identity: Arc::new(identity),
            });
            cached = self.cached_identity.borrow();
        }

        Ok(CellRef::map(cached, |cached| {
            &cached
                .as_ref()
                .expect("identity cache is populated")
                .identity
        }))
    }

    fn identity_root_at(&self, head: Oid) -> Result<Oid, RepositoryError> {
        let root = self
            .revwalk(head)?
            .last()
            .ok_or(RepositoryError::Doc(DocError::Missing))??;

        Ok(root.into())
    }

    /// Remove an existing repository
    pub fn remove(&self) -> Result<(), Error> {
        let path = self.backend.path();
        if path.exists() {
            fs::remove_dir_all(path)?;
        }
        Ok(())
    }

    /// Group our COB refs by object so we only load each COB once.
    fn local_cob_tips(&self, local: &RemoteId) -> Result<BTreeMap<TypedId, Vec<Oid>>, Error> {
        let mut tips = BTreeMap::<_, Vec<_>>::new();
        for (name, tip) in self.references_of(local)? {
            let name = name.as_str();
            let Some(suffix) = name
                .strip_prefix("refs/cobs/")
                .or_else(|| name.strip_prefix("refs/drafts/cobs/"))
            else {
                continue;
            };
            let Some((typename, id)) = suffix.split_once('/') else {
                continue;
            };
            let (Ok(type_name), Ok(id)) = (typename.parse(), id.parse()) else {
                log::warn!(target: "storage", "{}: Skipping invalid COB reference '{name}'", self.id);
                continue;
            };
            tips.entry(TypedId { type_name, id }).or_default().push(tip);
        }
        Ok(tips)
    }

    /// Keep the local peer, delegates of every accepted identity revision
    /// and authors whose refs establish reachability in the identity
    /// history or our own COB histories.
    ///
    /// N.b. failure to delete remotes or references will not result
    /// in an early exit. Instead, this method continues to delete the
    /// next available remote or reference.
    pub fn clean(&self, local: &RemoteId) -> Result<Vec<RemoteId>, RepositoryError> {
        // Refuse to prune if the stored head is no longer accepted.
        let head = self.identity_doc()?.commit;
        let root = self.identity_root()?.into();
        let delegates = self
            .identity_from(&root)?
            .revisions()
            .filter(|rev| rev.is_accepted())
            .flat_map(|rev| rev.delegates().iter().map(|did| **did))
            .collect::<BTreeSet<_>>();

        // Even a fork without a local identity ref needs to verify rad/id.
        let mut protected = self.local_cob_tips(local)?;
        protected
            .entry(TypedId {
                type_name: IDENTITY_TYPENAME.clone(),
                id: root,
            })
            .or_default()
            .push(head);

        let mut keep = BTreeSet::from([*local]);
        for (TypedId { type_name, id }, mut tips) in protected {
            let refs = object::Storage::objects(self, &type_name, &id)
                .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })
                .map_err(store::Error::from)?;
            if type_name == *IDENTITY_TYPENAME && id == root {
                // A deciding vote can come after the accepted revision. Its
                // ancestors can include votes on rejected branches by authors
                // who were never delegates of an accepted revision.
                tips.extend(refs.iter().filter_map(|r| {
                    let (owner, _) = git::parse_ref_namespaced::<RemoteId>(r.name.as_str()).ok()?;
                    delegates.contains(&owner).then_some(r.target.id)
                }));
            }
            keep.extend(object::info::required_authors(
                self, &type_name, &id, &refs, &tips,
            ));
        }
        keep.extend(delegates);

        let mut deleted = Vec::new();
        for id in self.remote_ids()? {
            let id = match id {
                Ok(id) => id,
                Err(e) => {
                    log::error!(target: "storage", "Failed to clean up remote: {e}");
                    continue;
                }
            };

            if keep.contains(&id) {
                continue;
            }

            let glob = git::fmt::refname!("refs/namespaces")
                .join(git::fmt::Component::from(&id))
                .with_pattern(git::fmt::refspec::STAR);
            let refs = match self.references_glob(&glob) {
                Ok(refs) => refs,
                Err(e) => {
                    log::error!(target: "storage", "Failed to clean up remote '{id}': {e}");
                    continue;
                }
            };
            for (refname, _) in refs {
                if let Ok(mut r) = self.backend.find_reference(refname.as_str()) {
                    if let Err(e) = r.delete() {
                        log::error!(target: "storage", "Failed to clean up reference '{refname}': {e}");
                    }
                } else {
                    log::error!(target: "storage", "Failed to clean up reference '{refname}'");
                }
            }
            deleted.push(id);
        }

        Ok(deleted)
    }

    /// Create the repository's identity branch.
    pub fn init(
        doc: &Doc,
        storage: &impl WriteStorage,
        signer: &impl crypto::Signer,
        format: ObjectFormat,
    ) -> Result<(Self, crate::git::Oid), RepositoryError> {
        let (doc_oid, doc_bytes) = doc.encode(format)?;
        let id = RepoId::from(doc_oid);
        let repo = Self::create(paths::repository(storage, &id), id, storage.info())?;
        let oid = repo.backend.blob(&doc_bytes)?; // Store document blob in repository.

        debug_assert_eq!(doc_oid, oid);

        let commit = doc.init(&repo, signer)?;

        Ok((repo, commit))
    }

    pub fn inspect(&self) -> Result<(), Error> {
        for r in self.backend.references()? {
            let r = r?;
            let name = r.name().map_err(|_| Error::InvalidRef)?;
            let oid = r.resolve()?.target().ok_or(Error::InvalidRef)?;

            println!("{oid} {name}");
        }
        Ok(())
    }

    /// Iterate over all references.
    pub fn references(
        &self,
    ) -> Result<impl Iterator<Item = Result<Ref, refs::Error>> + '_, git::raw::Error> {
        let refs = self
            .backend
            .references()?
            .map(|reference| {
                let r = reference?;

                match Ref::try_from(r) {
                    Err(err) => Err(err.into()),
                    Ok(r) => Ok(Some(r)),
                }
            })
            .filter_map(Result::transpose);

        Ok(refs)
    }

    /// Get the canonical project information.
    #[deprecated(note = "Use `Doc::project()` on `Self::identity_doc()`.")]
    pub fn project(&self) -> Result<Option<Project>, RepositoryError> {
        let identity = self.identity_doc()?;
        Ok(identity.project().transpose()?)
    }

    pub fn identity_doc_of(&self, remote: &RemoteId) -> Result<Doc, DocError> {
        let oid = self.identity_head_of(remote)?;
        Doc::load_at(oid, self).map(|d| d.into())
    }

    pub fn remote_ids(
        &self,
    ) -> Result<impl Iterator<Item = Result<RemoteId, refs::Error>> + '_, git::raw::Error> {
        let iter = self.backend.references_glob(SIGREFS_GLOB.as_str())?.map(
            |reference| -> Result<RemoteId, refs::Error> {
                let r = reference?;
                let name = r.name().map_err(|_| refs::Error::InvalidRef)?;
                let (id, _) = git::parse_ref_namespaced::<RemoteId>(name)?;

                Ok(id)
            },
        );
        Ok(iter)
    }

    pub fn remotes(
        &self,
    ) -> Result<impl Iterator<Item = Result<(RemoteId, Remote), refs::Error>> + '_, git::raw::Error>
    {
        let remotes =
            self.backend
                .references_glob(SIGREFS_GLOB.as_str())?
                .map(|reference| -> Result<_, _> {
                    let r = reference?;
                    let name = r.name().map_err(|_| refs::Error::InvalidRef)?;
                    let (id, _) = git::parse_ref_namespaced::<RemoteId>(name)?;
                    let remote = self.remote(&id)?;

                    Ok((id, remote))
                });
        Ok(remotes)
    }

    fn is_historically_signed_cob(
        &self,
        remote: &Remote,
        refname: &git::fmt::RefString,
        oid: Oid,
    ) -> bool {
        let Some(qualified) = refname.qualified() else {
            return false;
        };
        if !qualified.as_str().starts_with("refs/cobs/") {
            return false;
        }
        let mut next = remote.refs.parent().copied();
        while let Some(commit) = next {
            let Ok(Some(signed)) = SignedRefs::load_at(commit, remote.id(), self) else {
                break;
            };
            if let Some(target) = signed.refs().get(&qualified) {
                return target == oid;
            }
            next = signed.parent().copied();
        }
        false
    }
}

impl RemoteRepository for Repository {
    fn remotes(&self) -> Result<Remotes, refs::Error> {
        let mut remotes = Vec::new();
        for remote in Repository::remotes(self)? {
            remotes.push(remote?);
        }
        Ok(Remotes::from_iter(remotes))
    }

    fn remote(&self, remote: &RemoteId) -> Result<Remote, refs::Error> {
        let refs = SignedRefs::load(*remote, self)?;
        let refs = refs.ok_or_else(|| {
            refs::Error::from(refs::sigrefs::read::error::Read::MissingSigrefs {
                namespace: *remote,
            })
        })?;
        Ok(Remote::new(refs))
    }

    fn remote_refs_at(&self) -> Result<Vec<RefsAt>, refs::Error> {
        let mut all = Vec::new();

        for remote in self.remote_ids()? {
            let remote = remote?;
            let refs_at = RefsAt::new(self, remote)?;

            all.push(refs_at);
        }
        Ok(all)
    }
}

impl ValidateRepository for Repository {
    fn validate_remote(&self, remote: &Remote) -> Result<Validations, Error> {
        // Contains a copy of the signed refs of this remote.
        let mut signed = BTreeMap::from((*remote.refs).clone());
        let mut failures = Validations::default();
        let mut has_sigrefs = false;

        // Check all repository references, making sure they are present in the signed refs map.
        for (refname, oid) in self.references_of(&remote.id())? {
            // Skip validation of the signed refs branch, as it is not part of `Remote`.
            if refname == refs::SIGREFS_BRANCH.to_ref_string() {
                has_sigrefs = true;
                continue;
            }
            if let Some(signed_oid) = signed.remove(&refname) {
                if oid != signed_oid {
                    failures.push(Validation::MismatchedRef {
                        remote: remote.id(),
                        refname,
                        expected: signed_oid,
                        actual: oid,
                    });
                }
            } else if !self.is_historically_signed_cob(remote, &refname, oid) {
                failures.push(Validation::UnsignedRef(refname));
            }
        }

        if !has_sigrefs {
            failures.push(Validation::MissingRadSigRefs(remote.id()));
        }

        // The refs that are left in the map, are ones that were signed, but are not
        // in the repository. If any are left, bail.
        if let Some((name, _)) = signed.into_iter().next() {
            failures.push(Validation::MissingRef {
                refname: name,
                remote: remote.id(),
            });
        }

        // Nb. As it stands, it doesn't make sense to verify a single remote's identity branch,
        // since it is a COB.

        Ok(failures)
    }
}

impl ReadRepository for Repository {
    fn id(&self) -> RepoId {
        self.id
    }

    fn is_empty(&self) -> Result<bool, git::raw::Error> {
        Ok(self.remotes()?.next().is_none())
    }

    fn path(&self) -> &Path {
        self.backend.path()
    }

    fn blob_at<P: AsRef<Path>>(
        &self,
        commit_id: Oid,
        path: P,
    ) -> Result<git::raw::Blob<'_>, git::raw::Error> {
        let commit = self.backend.find_commit(git::raw::Oid::from(commit_id))?;
        let tree = commit.tree()?;
        let entry = tree.get_path(path.as_ref())?;
        let obj = entry.to_object(&self.backend)?;
        let blob = obj.into_blob().map_err(|_|
            crate::git::raw::Error::new(
                crate::git::raw::ErrorCode::NotFound,
                crate::git::raw::ErrorClass::None,
                format!("Path '{}' in tree of commit {commit_id} was expected to be a blob, but is not.", path.as_ref().display()),
            )
        )?;

        Ok(blob)
    }

    fn blob(&self, oid: Oid) -> Result<git::raw::Blob<'_>, git::raw::Error> {
        self.backend.find_blob(oid.into())
    }

    fn reference(
        &self,
        remote: &RemoteId,
        name: &git::fmt::Qualified,
    ) -> Result<git::raw::Reference<'_>, git::raw::Error> {
        let name = name.with_namespace(remote.into());
        self.backend.find_reference(&name)
    }

    fn reference_oid(
        &self,
        remote: &RemoteId,
        reference: &git::fmt::Qualified,
    ) -> Result<Oid, crate::git::raw::Error> {
        let name = reference.with_namespace(remote.into());
        let oid = self.backend.refname_to_id(&name)?;

        Ok(oid.into())
    }

    fn commit(&self, oid: Oid) -> Result<git::raw::Commit<'_>, git::raw::Error> {
        self.backend.find_commit(oid.into())
    }

    fn revwalk(&self, head: Oid) -> Result<git::raw::Revwalk<'_>, git::raw::Error> {
        let mut revwalk = self.backend.revwalk()?;
        revwalk.push(head.into())?;

        Ok(revwalk)
    }

    fn contains(&self, oid: Oid) -> Result<bool, crate::git::raw::Error> {
        self.backend.odb().map(|odb| odb.exists(oid.into()))
    }

    fn is_ancestor_of(&self, ancestor: Oid, head: Oid) -> Result<bool, crate::git::raw::Error> {
        self.backend
            .graph_descendant_of(head.into(), ancestor.into())
    }

    /// The published references of the given `remote`.
    ///
    /// Note that this includes all references, including `refs/rad/sigrefs`.
    /// This reference must be removed before signing the payload.
    ///
    /// # Skipped References
    ///
    /// References created by [`staging::patch`], i.e. references that begin
    /// with `refs/tmp/heads`, are skipped.
    ///
    /// [`staging::patch`]: crate::git::refs::storage::staging::patch
    fn references_of(&self, remote: &RemoteId) -> Result<Refs, Error> {
        let entries = self
            .backend
            .references_glob(format!("refs/namespaces/{remote}/*").as_str())?;

        let mut refs = Refs::new();

        for e in entries {
            let e = e?;
            let name = e.name().map_err(|_| Error::InvalidRef)?;
            let (_, refname) = git::parse_ref::<RemoteId>(name)?;
            let oid = e.resolve()?.target().ok_or(Error::InvalidRef)?;
            let (_, category, subcategory, _) = refname.non_empty_components();

            match (category.as_str(), subcategory.as_str()) {
                ("tmp", "heads") => continue,
                _ => {
                    refs.insert(refname.into(), oid.into());
                }
            }
        }
        Ok(refs)
    }

    fn references_glob(
        &self,
        pattern: &PatternStr,
    ) -> Result<Vec<(Qualified<'_>, Oid)>, crate::git::raw::Error> {
        let mut refs = Vec::new();

        for r in self.backend.references_glob(pattern)? {
            let r = r?;

            let Some(oid) = r.resolve()?.target() else {
                continue;
            };

            if let Some(name) = r
                .name()
                .ok()
                .and_then(|n| git::fmt::RefStr::try_from_str(n).ok())
                .and_then(git::fmt::Qualified::from_refstr)
            {
                refs.push((name.to_owned(), oid.into()));
            }
        }
        Ok(refs)
    }

    fn identity_doc_at(&self, head: Oid) -> Result<DocAt, IdentityDocError> {
        let identity = self.identity()?;
        let revision = identity
            .revision(&head)
            .filter(|r| r.is_accepted())
            .ok_or(IdentityDocError::UnacceptedRevision(head))?;

        Ok(DocAt {
            commit: revision.id,
            blob: revision.blob,
            doc: revision.doc.clone(),
        })
    }

    fn nearest_identity_doc_at(
        &self,
        head: Oid,
        context: &mut IdentityLookup,
    ) -> Result<DocAt, IdentityDocError> {
        let identity = self.cached_identity(context)?;
        let revision = identity
            .nearest_accepted(&head)
            .ok_or(IdentityDocError::UnacceptedRevision(head))?;

        Ok(DocAt {
            commit: revision.id,
            blob: revision.blob,
            doc: revision.doc.clone(),
        })
    }

    fn head(&self) -> Result<(Qualified<'_>, Oid), RepositoryError> {
        self.resolve_ref(&git::fmt::refname!("HEAD"))
    }

    fn canonical_head(&self) -> Result<(Qualified<'_>, Oid), RepositoryError> {
        self.canonical_ref(&git::fmt::refname!("HEAD"))
    }

    fn identity_head(&self) -> Result<Oid, RepositoryError> {
        let result = self
            .backend
            .refname_to_id(CANONICAL_IDENTITY.as_str())
            .map(Oid::from);

        match result {
            Ok(oid) => Ok(oid),
            Err(err) if err.is_not_found() => self.canonical_identity_head(),
            Err(err) => Err(err.into()),
        }
    }

    fn identity_head_of(&self, remote: &RemoteId) -> Result<Oid, crate::git::raw::Error> {
        self.reference_oid(remote, &git::refs::storage::IDENTITY_BRANCH)
    }

    fn identity_root(&self) -> Result<Oid, RepositoryError> {
        let head = self
            .backend
            .refname_to_id(CANONICAL_IDENTITY.as_str())?
            .into();
        if let Some(cached) = self.cached_identity_root.get()
            && cached.head == head
        {
            return Ok(cached.root);
        }
        let root = self.identity_root_at(head)?;
        self.cached_identity_root
            .set(Some(CachedIdentityRoot { head, root }));

        Ok(root)
    }

    fn identity_from(&self, root: &ObjectId) -> Result<CellRef<'_, Identity>, store::Error> {
        Ok(CellRef::map(self.cached_identity_from(root)?, Arc::as_ref))
    }

    fn canonical_identity_head(&self) -> Result<Oid, RepositoryError> {
        let blob = match self.backend.find_blob(self.id.deref().into()) {
            Ok(blob) => blob,
            Err(err) if err.is_not_found() => return Err(RepositoryError::Doc(DocError::Missing)),
            Err(err) => return Err(err.into()),
        };

        let doc = Doc::from_blob(&blob)?;
        let delegates = doc.delegates();

        if delegates.len() != 1 {
            log::debug!(target: "storage", "Root identity document (blob '{}') has {} delegates, expected exactly 1.", self.id, delegates.len());
            return Err(RepositoryError::Doc(DocError::Missing));
        }

        let founder = delegates.first();

        let root = match self.reference_oid(founder, &git::refs::storage::IDENTITY_ROOT) {
            Ok(root) => {
                log::debug!(target: "storage", "Resolved {} via '{}' in founder {founder}'s namespace", Address::new(self.id, &IDENTITY_TYPENAME, root), git::refs::storage::IDENTITY_ROOT.as_str());
                root
            }
            Err(err) if err.is_not_found() => {
                // In case the namespace of the founder does not exist,
                // or does not have `rad/root`, attempt to find the root
                // by walking backwards from `rad/id`, which tracks the
                // head of the identity COB.
                let root = self
                    .identity_root()
                    .or_else(|err| {
                        if err.is_not_found() {
                            self.founder_identity_root(founder)
                        } else {
                            Err(err)
                        }
                    })
                    .map_err(|err| {
                        if err.is_not_found() {
                            RepositoryError::Doc(DocError::Missing)
                        } else {
                            err
                        }
                    })?;

                log::debug!(target: "storage", "Resolved {} via the repository identity root", Address::new(self.id, &IDENTITY_TYPENAME, root));
                root
            }
            Err(err) => {
                log::debug!(target: "storage", "Failed to find identity root for founder '{founder}' of identity document '{}': {err}", self.id);
                return Err(RepositoryError::Doc(DocError::Missing));
            }
        };

        let doc_at_root = Doc::load_at(root, self)?;

        if doc_at_root.blob != *self.id {
            log::debug!(target: "storage", "Root identity document (blob '{}') resolved via '{}' does not match the expected identity document (blob '{}').", doc_at_root.blob, CANONICAL_IDENTITY.as_str(), self.id);
            return Err(RepositoryError::Doc(DocError::Missing));
        }

        Ok(self.identity_from(&root.into())?.head())
    }

    fn merge_base(&self, left: &Oid, right: &Oid) -> Result<Oid, crate::git::raw::Error> {
        self.backend
            .merge_base(left.into(), right.into())
            .map(Oid::from)
    }

    fn object_format(&self) -> radicle_oid::ObjectFormat {
        self.id.object_format()
    }
}

impl WriteRepository for Repository {
    fn update_canonical_refs<'a>(
        &self,
        symbolic: &git::canonical::symbolic::SymbolicRefs,
        direct: impl IntoIterator<Item = (&'a Qualified<'a>, Oid)>,
        message: &str,
    ) -> Result<(), RepositoryError> {
        use std::io::Write as _;

        let mut input = Vec::new();
        for (name, target) in symbolic.iter() {
            // Updating a branch implicitly updates HEAD if it points there.
            // Git rejects a second update of HEAD in the same transaction.
            match self.backend.find_reference(name.as_str()) {
                Ok(r) if r.symbolic_target()? == Some(target.as_refstr().as_str()) => continue,
                Err(e) if !e.is_not_found() => return Err(e.into()),
                _ => {}
            }
            writeln!(input, "symref-update {name} {target}").map_err(Error::Io)?;
        }
        for (name, oid) in direct {
            writeln!(input, "update {name} {oid}").map_err(Error::Io)?;
        }
        if input.is_empty() {
            return Ok(());
        }

        self.commit_refs(&input, message).map_err(Error::Io)?;
        Ok(())
    }

    fn set_identity_head_to(&self, commit: Oid) -> Result<(), RepositoryError> {
        log::debug!(target: "storage", "{}: Setting ref: {} -> {}", self.id, *CANONICAL_IDENTITY, commit);
        self.raw().reference(
            CANONICAL_IDENTITY.as_str(),
            commit.into(),
            true,
            "set-local-branch (radicle)",
        )?;
        Ok(())
    }

    fn set_remote_identity_root_to(
        &self,
        remote: &RemoteId,
        root: Oid,
    ) -> Result<(), RepositoryError> {
        let refname = git::refs::storage::id_root(remote);

        self.raw()
            .reference(refname.as_str(), root.into(), true, "set-id-root (radicle)")?;

        Ok(())
    }

    fn set_user(&self, info: &UserInfo) -> Result<(), Error> {
        let mut config = self.backend.config()?;
        config.set_str("user.name", &info.name())?;
        config.set_str("user.email", &info.email())?;
        Ok(())
    }

    fn raw(&self) -> &git::raw::Repository {
        &self.backend
    }
}

impl SignRepository for Repository {
    fn sign_refs(&self, signer: &impl crypto::Signer) -> Result<SignedRefs, RepositoryError> {
        self.sign_refs_with(signer, false)
    }

    fn force_sign_refs(&self, signer: &impl crypto::Signer) -> Result<SignedRefs, RepositoryError> {
        self.sign_refs_with(signer, true)
    }
}

impl Repository {
    fn founder_identity_root(&self, founder: &RemoteId) -> Result<Oid, RepositoryError> {
        let head = self.identity_head_of(founder)?;
        let root = self.identity_root_at(head)?;

        log::debug!(target: "storage", "Resolved {} via '{}' in founder {founder}'s namespace", Address::new(self.id, &IDENTITY_TYPENAME, root), git::refs::storage::IDENTITY_BRANCH.as_str());
        Ok(root)
    }

    fn sign_refs_with(
        &self,
        signer: &impl crypto::Signer,
        force: bool,
    ) -> Result<SignedRefs, RepositoryError> {
        let remote = signer.public_key();
        // Ensure the root reference is set, which is checked during sigref verification.
        if self
            .reference_oid(remote, &git::refs::storage::IDENTITY_ROOT)
            .is_err()
        {
            self.set_remote_identity_root(remote)?;
        }

        let committer = refs::sigrefs::git::Committer::from_env_or_now(remote);

        let refs = self.references_of(remote)?;
        let signed = if force {
            refs.force_save(*remote, committer, self, signer)?
        } else {
            refs.save(*remote, committer, self, signer)?
        };

        Ok(signed)
    }
}

impl sigrefs::git::object::Reader for Repository {
    fn read_commit(
        &self,
        oid: &Oid,
    ) -> Result<Option<Vec<u8>>, sigrefs::git::object::error::ReadCommit> {
        self.backend.read_commit(oid)
    }

    fn read_blob(
        &self,
        commit: &Oid,
        path: &Path,
    ) -> Result<Option<sigrefs::git::object::Blob>, sigrefs::git::object::error::ReadBlob> {
        self.backend.read_blob(commit, path)
    }
}

impl sigrefs::git::object::Writer for Repository {
    fn write_tree(
        &self,
        refs: sigrefs::git::object::RefsEntry,
        signature: sigrefs::git::object::SignatureEntry,
    ) -> Result<Oid, sigrefs::git::object::error::WriteTree> {
        self.backend.write_tree(refs, signature)
    }

    fn write_commit(&self, bytes: &[u8]) -> Result<Oid, sigrefs::git::object::error::WriteCommit> {
        self.backend.write_commit(bytes)
    }
}

impl sigrefs::git::reference::Reader for Repository {
    fn find_reference(
        &self,
        reference: &git::fmt::Namespaced,
    ) -> Result<Option<Oid>, sigrefs::git::reference::error::FindReference> {
        sigrefs::git::reference::Reader::find_reference(&self.backend, reference)
    }
}

impl sigrefs::git::reference::Writer for Repository {
    fn write_reference(
        &self,
        reference: &git::fmt::Namespaced,
        commit: Oid,
        parent: Option<Oid>,
        reflog: String,
    ) -> Result<(), sigrefs::git::reference::error::WriteReference> {
        self.backend
            .write_reference(reference, commit, parent, reflog)
    }
}

pub mod paths {
    use std::path::PathBuf;

    use super::ReadStorage;
    use super::RepoId;

    pub fn repository<S: ReadStorage>(storage: &S, proj: &RepoId) -> PathBuf {
        storage.path().join(proj.canonical())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {

    use super::*;
    use crate::git;

    use crate::crypto::{Signer as _, SigningKey};
    use crate::storage::{ReadRepository, ReadStorage};
    use crate::test::fixtures;

    #[test]
    fn canonical_refs_commit_together() {
        let node = crate::test::setup::NodeWithRepo::default();
        let repo = &node.repo;
        let (branch, oid) = repo.head().unwrap();
        let refs = repo.identity_doc().unwrap().canonical_refs().unwrap();
        let other = git::fmt::qualified!("refs/heads/other");
        repo.backend.set_head(other.as_str()).unwrap();
        repo.backend
            .find_reference(branch.as_str())
            .unwrap()
            .delete()
            .unwrap();

        // A missing object prevents both the branch creation and HEAD change.
        let missing = "1111111111111111111111111111111111111111"
            .parse::<Oid>()
            .unwrap();
        assert!(
            repo.update_canonical_refs(refs.symbolic(), [(&branch, missing)], "test")
                .is_err()
        );
        assert_eq!(
            repo.backend
                .find_reference("HEAD")
                .unwrap()
                .symbolic_target()
                .unwrap(),
            Some(other.as_str())
        );
        assert!(
            repo.backend
                .find_reference(branch.as_str())
                .is_err_and(|e| e.is_not_found())
        );

        repo.update_canonical_refs(refs.symbolic(), [(&branch, oid)], "test")
            .unwrap();
        assert_eq!(
            repo.backend.head().unwrap().name().unwrap(),
            branch.as_str()
        );
        assert_eq!(
            Oid::from(repo.backend.refname_to_id(branch.as_str()).unwrap()),
            oid
        );
        // HEAD already points at the branch being updated.
        repo.update_canonical_refs(refs.symbolic(), [(&branch, oid)], "test")
            .unwrap();
    }

    #[test]
    fn canonical_ref_uses_the_identity_and_namespaced_refs() {
        let node = crate::test::setup::NodeWithRepo::default();
        let repo = &node.repo;
        let (branch, oid) = repo.head().unwrap();
        let name = branch.to_ref_string();
        let head = git::fmt::refname!("HEAD");

        // Neither the local symbolic target nor its branch tip is authoritative.
        repo.backend.set_head("refs/heads/other").unwrap();
        repo.backend
            .find_reference(name.as_str())
            .unwrap()
            .delete()
            .unwrap();
        let expected = (branch, oid);
        assert_eq!(repo.canonical_ref(&name).unwrap(), expected);
        assert_eq!(repo.canonical_ref(&head).unwrap(), expected);
        assert_eq!(repo.canonical_head().unwrap(), expected);
        let other = git::fmt::refname!("refs/heads/other");
        assert!(matches!(
            repo.canonical_ref(&other),
            Err(RepositoryError::MissingRefRule(name)) if name == other
        ));
    }

    #[test]
    fn resolve_ref_prefers_local_refs_and_falls_back_to_quorum() {
        let node = crate::test::setup::NodeWithRepo::default();
        let repo = &node.repo;
        let expected = repo.canonical_head().unwrap();
        let name = expected.0.to_ref_string();
        let other = git::fmt::qualified!("refs/heads/other");
        repo.backend
            .reference(other.as_str(), expected.1.into(), false, "local branch")
            .unwrap();
        repo.backend.set_head(other.as_str()).unwrap();
        assert_eq!(repo.head().unwrap(), (other, expected.1));
        assert_eq!(repo.canonical_head().unwrap(), expected);

        repo.backend.set_head_detached(expected.1.into()).unwrap();
        assert_eq!(repo.head().unwrap(), expected);

        repo.backend.set_head(name.as_str()).unwrap();
        repo.backend
            .find_reference(name.as_str())
            .unwrap()
            .delete()
            .unwrap();
        assert_eq!(repo.resolve_ref(&name).unwrap(), expected);
        assert_eq!(repo.head().unwrap(), expected);
        assert!(
            repo.backend
                .find_reference(name.as_str())
                .is_err_and(|err| err.is_not_found())
        );
    }

    #[test]
    fn scan_skips_unsupported_repositories() {
        let tmp = tempfile::tempdir().unwrap();
        let storage = Storage::open(tmp.path().join("storage"), fixtures::user()).unwrap();
        let (rid, _, _, _) =
            fixtures::project(tmp.path().join("project"), &storage, &SigningKey::mock(54)).unwrap();
        let dir = storage
            .path()
            .join(multibase::encode(multibase::Base::Base58Btc, [1; 32]));
        fs::create_dir(&dir).unwrap();
        let repos = storage.repositories().unwrap().infos;
        assert_eq!(repos.len(), 1);
        assert_eq!(repos.first().unwrap().rid, rid);
        assert!(dir.exists());

        let invalid = multibase::encode(multibase::Base::Base58Btc, [1; 21]);
        fs::create_dir(storage.path().join(&invalid)).unwrap();
        assert!(
            matches!(storage.repositories(), Err(Error::InvalidId(name)) if name == invalid.as_str())
        );
    }

    #[test]
    fn repositories_report_incomplete_identities() {
        use crate::test::{cob, setup::NodeWithRepo};

        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(42);
        let root = repo.identity_root().unwrap();
        let legacy = cob::as_tree_only(&repo, &node.signer, root);

        // An unsupported tree-only tip need not affect the accepted head.
        cob::publish(&repo, &bob, &IDENTITY_TYPENAME, &root.into(), legacy);
        let repos = node.storage.repositories().unwrap();
        assert_eq!(repos.infos.len(), 1);
        assert!(repos.broken.is_empty());

        // An absent object with no evidence of pruning is not a repair.
        repo.set_identity_head_to(legacy).unwrap();
        assert!(matches!(
            repo.identity_from(&legacy.into()),
            Err(store::Error::NotFound(_, missing)) if missing == ObjectId::from(legacy)
        ));
        let err = repo.identity_doc().unwrap_err();
        assert!(!err.is_missing_namespaces());
        assert_eq!(err.missing_namespaces().len(), 0);
        let repos = node.storage.repositories().unwrap();
        assert!(repos.infos.is_empty());
        assert!(repos.broken.is_empty());

        cob::publish(&repo, &bob, &IDENTITY_TYPENAME, &legacy.into(), legacy);
        let err = repo.identity_doc().unwrap_err();
        assert!(err.is_missing_namespaces());
        assert!(err.missing_namespaces().eq([node.signer.public_key()]));
        let repos = node.storage.repositories().unwrap();
        assert!(repos.infos.is_empty());
        assert_eq!(repos.broken, [repo.id()]);
    }

    #[test]
    fn identity_cache_tracks_tip_owners() {
        use crate::test::{cob, setup::NodeWithRepo};

        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let bob = SigningKey::mock(42);
        let root = cob::as_tree_only(&repo, &node.signer, repo.identity_root().unwrap());
        let id = ObjectId::from(root);

        cob::publish(&repo, &node.signer, &IDENTITY_TYPENAME, &id, root);
        cob::publish(&repo, &bob, &IDENTITY_TYPENAME, &id, root);
        assert_eq!(repo.identity_from(&id).unwrap().head(), root);

        object::Storage::remove(&*repo, node.signer.public_key(), &IDENTITY_TYPENAME, &id).unwrap();
        assert!(matches!(
            repo.identity_from(&id),
            Err(store::Error::PrunedRoot(err))
                if err.id() == &id && err.authors() == &BTreeSet::from([node.signer.public_key().into()])
        ));
    }

    #[test]
    fn references_of() {
        let tmp = tempfile::tempdir().unwrap();
        let signer = SigningKey::mock(54);
        let storage = Storage::open(tmp.path().join("storage"), fixtures::user()).unwrap();

        transport::local::register(storage.clone());

        let (rid, _, _, _) =
            fixtures::project(tmp.path().join("project"), &storage, &signer).unwrap();
        let repo = storage.repository(rid).unwrap();
        let id = repo.identity().unwrap().head();
        let cob = format!("refs/cobs/xyz.radicle.id/{id}");

        let mut refs = repo
            .references_of(signer.public_key())
            .unwrap()
            .keys()
            .map(|r| r.to_string())
            .collect::<Vec<_>>();
        refs.sort();

        assert_eq!(
            refs,
            vec![
                &cob,
                "refs/heads/master",
                "refs/rad/id",
                "refs/rad/root",
                "refs/rad/sigrefs"
            ]
        );
    }

    #[test]
    fn canonical_identity_head_without_founder_identity_root() {
        let tmp = tempfile::tempdir().unwrap();
        let signer = SigningKey::mock(54);
        let storage = Storage::open(tmp.path().join("storage"), fixtures::user()).unwrap();

        transport::local::register(storage.clone());

        let (rid, _, _, _) =
            fixtures::project(tmp.path().join("project"), &storage, &signer).unwrap();
        let repo = storage.repository(rid).unwrap();
        let expected = repo.canonical_identity_head().unwrap();

        let founder = signer.public_key();
        repo.raw()
            .find_reference(git::refs::storage::id_root(founder).as_str())
            .unwrap()
            .delete()
            .unwrap();
        repo.raw()
            .find_reference(CANONICAL_IDENTITY.as_str())
            .unwrap()
            .delete()
            .unwrap();

        assert_eq!(repo.canonical_identity_head().unwrap(), expected);
    }

    #[test]
    fn sign_refs() {
        let tmp = tempfile::tempdir().unwrap();
        let signer = SigningKey::mock(0xb4);
        let storage = Storage::open(tmp.path(), fixtures::user()).unwrap();
        let alice = signer.public_key();
        let (rid, _, working, _) =
            fixtures::project(tmp.path().join("project"), &storage, &signer).unwrap();
        let stored = storage.repository(rid).unwrap();
        let sig =
            git::raw::Signature::now(&alice.to_string(), "anonymous@radicle.example.com").unwrap();
        let head = working.head().unwrap().peel_to_commit().unwrap();

        git::commit(
            &working,
            &head,
            &git::fmt::RefString::try_from(format!("refs/remotes/{alice}/heads/master")).unwrap(),
            "Second commit",
            &sig,
            &head.tree().unwrap(),
        )
        .unwrap();

        let signed = stored.sign_refs(&signer).unwrap();
        let remote = stored.remote(alice).unwrap();
        let mut unsigned = stored.references_of(alice).unwrap();

        // The signed refs doesn't contain the signature ref itself.
        unsigned.remove_sigrefs().unwrap();

        assert_eq!(remote.refs.refs(), signed.refs());
        assert_eq!(*remote.refs.refs(), unsigned);
    }
}
