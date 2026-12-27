use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::str::FromStr;

use fetch::git::refs::Applied;
use fetch::{Allowed, BlockList};
use localtime::LocalTime;
pub(crate) use protocol::worker::fetch::error;
use protocol::worker::fetch::{FetchResult, UpdatedCanonicalRefs};
use protocol::worker::{FetchJob, FetchPurpose};
use radicle::cob::TypedId;
use radicle::cob::store::access::ReadOnly;
use radicle::crypto::PublicKey;
use radicle::prelude::NodeId;
use radicle::prelude::RepoId;
use radicle::storage::git::Repository;
use radicle::storage::git::TempRepository;
use radicle::storage::{
    IdentityLookup, ReadRepository, ReadStorage as _, RefUpdate, RemoteRepository,
    WriteRepository as _,
};
use radicle::{Storage, cob, git, node};

use super::channels::ChannelsFlush;

pub enum Handle {
    Clone {
        handle: fetch::Handle<TempRepository, ChannelsFlush>,
    },
    Pull {
        handle: fetch::Handle<Repository, ChannelsFlush>,
        notifications: node::notifications::StoreWriter,
    },
}

impl Handle {
    pub fn new(
        rid: RepoId,
        local: PublicKey,
        storage: &Storage,
        follow: Allowed,
        blocked: BlockList,
        channels: ChannelsFlush,
        notifications: node::notifications::StoreWriter,
    ) -> Result<Self, error::Handle> {
        let exists = storage.contains(&rid)?;
        if exists {
            let repo = storage.repository(rid)?;
            let handle = fetch::Handle::new(local, repo, follow, blocked, channels)?;
            Ok(Handle::Pull {
                handle,
                notifications,
            })
        } else {
            let repo = storage.temporary_repository(rid)?;
            let handle = fetch::Handle::new(local, repo, follow, blocked, channels)?;
            Ok(Handle::Clone { handle })
        }
    }

    pub fn fetch<D: node::refs::Store>(
        self,
        job: FetchJob,
        storage: &Storage,
        cache: &mut cob::cache::StoreWriter,
        refsdb: &mut D,
    ) -> Result<FetchResult, error::Fetch> {
        let FetchJob {
            rid,
            remote,
            refs_at,
            config,
            purpose,
        } = job;
        let (result, clone, notifs) = match self {
            Self::Clone { mut handle } => {
                log::debug!(target: "worker", "{} cloning from {remote}", handle.local());
                match fetch::clone(&mut handle, config, remote) {
                    Err(err) => {
                        handle.into_inner().cleanup();
                        return Err(err.into());
                    }
                    Ok(result) => {
                        if result.is_success() {
                            handle.into_inner().mv(storage.path_of(&rid))?;
                        } else {
                            handle.into_inner().cleanup();
                        }
                        (result, true, None)
                    }
                }
            }
            Self::Pull {
                mut handle,
                notifications,
            } => {
                log::debug!(target: "worker", "{} pulling from {remote}", handle.local());
                let result = fetch::pull(&mut handle, config, remote, refs_at)?;
                (result, false, Some(notifications))
            }
        };

        for rejected in result.rejected() {
            log::debug!(target: "worker", "Rejected update for {}", rejected.refname())
        }

        match result {
            fetch::FetchResult::Failed {
                threshold,
                delegates,
                validations,
            } => {
                for fail in validations.iter() {
                    log::warn!(target: "worker", "Validation error: {fail}");
                }
                Err(error::Fetch::Validation {
                    threshold,
                    delegates: delegates.into_iter().map(|key| key.to_string()).collect(),
                })
            }
            fetch::FetchResult::Success {
                applied,
                remotes,
                validations,
            } => {
                for warn in validations {
                    log::debug!(target: "worker", "Validation error: {warn}");
                }

                // N.b. We do not go through handle for this since the cloning handle
                // points to a repository that is temporary and gets moved by [`mv`].
                let repo = storage.repository(rid)?;
                // Clones already verified and set the identity before the move.
                if !clone {
                    // A legacy clone may still lack the vote needed to verify
                    // its current head. Never replace it with an older one.
                    repo.identity_doc()?;
                    repo.set_identity_head()?;
                }

                let canonical = match set_canonical_refs(&repo, &applied) {
                    Ok(updates) => updates,
                    Err(e) => {
                        log::warn!(target: "worker", "Failed to set canonical references for {rid}: {e}");
                        UpdatedCanonicalRefs::default()
                    }
                };

                // Notifications are only posted for pulls, not clones.
                if let Some(mut store) = notifs {
                    // Only create notifications for repos that we have
                    // contributed to in some way; otherwise, our inbox will
                    // be flooded by all the repos we are seeding.
                    if repo.remote(&storage.info().key).is_ok() {
                        notify(&rid, &applied, &mut store)?;
                    }
                }

                match purpose {
                    FetchPurpose::Sync => cache_cobs(&rid, &applied.updated, &repo, cache)?,
                    FetchPurpose::RepairIdentity => cache_all_cobs(&repo, cache)?,
                }
                cache_refs(&rid, &applied.updated, refsdb)?;

                Ok(FetchResult {
                    updated: applied.updated,
                    canonical,
                    namespaces: remotes.into_iter().collect(),
                    doc: repo.identity_doc()?,
                    clone,
                })
            }
        }
    }
}

// Post notifications for the given refs.
fn notify(
    rid: &RepoId,
    refs: &fetch::git::refs::Applied<'static>,
    store: &mut node::notifications::StoreWriter,
) -> Result<(), error::Fetch> {
    let now = LocalTime::now();

    for update in refs.updated.iter() {
        if let Some(r) = update.name().to_namespaced() {
            let r = r.strip_namespace();
            if r == *git::refs::storage::SIGREFS_BRANCH {
                // Don't notify about signed refs.
                continue;
            }
            if r == *git::refs::storage::IDENTITY_BRANCH {
                // Don't notify about the peers's identity branch pointer, since there will
                // be a separate notification on the identity COB itself.
                continue;
            }
            if r == *git::refs::storage::IDENTITY_ROOT {
                // Don't notify about the peers's identity root pointer. This is only used
                // for sigref verification.
                continue;
            }
            if let Some(rest) = r.strip_prefix(git::fmt::refname!("refs/heads/patches"))
                && radicle::cob::ObjectId::from_str(rest.as_str()).is_ok()
            {
                // Don't notify about patch branches, since we already get
                // notifications about patch updates.
                continue;
            }
        }
        if let RefUpdate::Skipped { .. } = update {
            // Don't notify about skipped refs.
        } else if let Err(e) = store.insert(rid, update, now) {
            log::debug!(
                target: "worker",
                "Failed to update notification store for {rid}: {e}"
            );
        }
    }
    Ok(())
}

/// Cache certain ref updates in our database.
fn cache_refs<D>(repo: &RepoId, refs: &[RefUpdate], db: &mut D) -> Result<(), node::refs::Error>
where
    D: node::refs::Store,
{
    let time = LocalTime::now();

    for r in refs {
        let name = r.name();
        let (namespace, qualified) = match radicle::git::parse_ref_namespaced(name) {
            Err(e) => {
                log::debug!(target: "worker", "Git reference is invalid: {name:?}: {e}");
                log::debug!(target: "worker", "Skipping refs caching for fetch of {repo}");
                break;
            }
            Ok((n, q)) => (n, q),
        };
        if qualified != *git::refs::storage::SIGREFS_BRANCH {
            // Only cache `rad/sigrefs`.
            continue;
        }
        log::trace!(target: "node", "Updating cache for {name} in {repo}");

        let result = match r {
            RefUpdate::Updated { new, .. } => db.set(repo, &namespace, &qualified, *new, time),
            RefUpdate::Created { oid, .. } => db.set(repo, &namespace, &qualified, *oid, time),
            RefUpdate::Deleted { .. } => db.delete(repo, &namespace, &qualified),
            RefUpdate::Skipped { .. } => continue,
        };

        if let Err(e) = result {
            log::debug!(target: "worker", "Failed to update git refs cache for {name:?}: {e}");
            log::debug!(target: "worker", "Skipping refs caching for fetch of {repo}");
            break;
        }
    }
    Ok(())
}

/// Cache migration skips repositories without a verified identity. After
/// repair, include issues and patches whose refs were unchanged by the pull.
fn cache_all_cobs(repo: &Repository, cache: &cob::cache::StoreWriter) -> Result<(), error::Cache> {
    let issues = cob::issue::Issues::open(repo, ReadOnly)?;
    let patches = cob::patch::Patches::open(repo, ReadOnly)?;
    cob::issue::Cache::open(issues, cache.clone())
        .write_all(|_, _| ControlFlow::Continue(()))
        .map_err(|e| error::Cache::Rebuild(Box::new(e)))?;
    cob::patch::Cache::open(patches, cache.clone())
        .write_all(|_, _| ControlFlow::Continue(()))
        .map_err(|e| error::Cache::Rebuild(Box::new(e)))?;
    Ok(())
}

/// Update cached issues and patches affected by the fetched refs.
fn cache_cobs<S, C>(
    rid: &RepoId,
    refs: &[RefUpdate],
    storage: &S,
    cache: &mut C,
) -> Result<(), error::Cache>
where
    S: ReadRepository + cob::Store<Namespace = NodeId>,
    C: cob::cache::Update<cob::issue::Issue> + cob::cache::Update<cob::patch::Patch>,
    C: cob::cache::Remove<cob::issue::Issue> + cob::cache::Remove<cob::patch::Patch>,
{
    let mut context = IdentityLookup::default();
    let issues = cob::store::Store::<cob::issue::Issue, _, _>::open(storage, ReadOnly)?;
    let patches = cob::store::Store::<cob::patch::Patch, _, _>::open(storage, ReadOnly)?;

    for update in refs {
        match update {
            RefUpdate::Updated { name, .. }
            | RefUpdate::Created { name, .. }
            | RefUpdate::Deleted { name, .. } => match name.to_namespaced() {
                Some(name) => {
                    let Some(identifier) = cob::TypedId::from_namespaced(&name)? else {
                        continue;
                    };
                    if identifier.is_issue() {
                        update_or_remove(&issues, cache, rid, identifier, &mut context)?;
                    } else if identifier.is_patch() {
                        update_or_remove(&patches, cache, rid, identifier, &mut context)?;
                    } else {
                        // Unknown COB, don't cache.
                        continue;
                    }
                }
                None => continue,
            },
            RefUpdate::Skipped { .. } => { /* Do nothing */ }
        }
    }

    Ok(())
}

/// Update or remove a cache entry.
fn update_or_remove<T, Repo, C>(
    store: &cob::store::Store<T, Repo, ReadOnly>,
    cache: &mut C,
    rid: &RepoId,
    tid: TypedId,
    context: &mut <T as cob::Evaluate<Repo>>::Context,
) -> Result<(), error::Cache>
where
    T: cob::Evaluate<Repo> + cob::store::Cob + cob::store::CobWithType,
    Repo: cob::Store<Namespace = NodeId> + ReadRepository,
    C: cob::cache::Update<T> + cob::cache::Remove<T>,
{
    match store.get_with_reachability_in(&tid.id, context) {
        // A pruned root still tells clients which namespaces to fetch.
        Ok(loaded) if loaded.object.is_some() || !loaded.unreachable_authors.is_empty() => {
            return cache.update_loaded(rid, &loaded).map(|_| ()).map_err(|e| {
                error::Cache::Update {
                    id: tid.id,
                    type_name: tid.type_name,
                    err: e.into(),
                }
            });
        }
        Ok(_) => {}
        Err(e) => {
            // Object was found, but failed to load. Fall-through.
            log::debug!(target: "fetch", "Failed to load COB {tid} from storage: {e}");
        }
    }
    // The object has either been removed entirely from the repository,
    // or it failed to load. So we also remove it from the cache.
    cob::cache::Remove::<T>::remove(cache, &tid.id)
        .map(|_| ())
        .map_err(|e| error::Cache::Remove {
            id: tid.id,
            type_name: tid.type_name,
            err: Box::new(e),
        })?;

    Ok(())
}

fn set_canonical_refs(
    repo: &Repository,
    applied: &Applied,
) -> Result<UpdatedCanonicalRefs, error::Canonical> {
    const LOG_MESSAGE: &str = "set-canonical-reference from fetch (radicle)";

    let crefs = repo.identity()?.doc().canonical_refs()?;

    let rules = crefs.rules();

    let mut updated_refs = UpdatedCanonicalRefs::default();
    let refnames = applied
        .updated
        .iter()
        .filter_map(|update| match update {
            RefUpdate::Updated { name, .. } | RefUpdate::Created { name, .. } => {
                let name = name.clone().into_qualified()?;
                let name = name.to_namespaced()?;
                Some(name.strip_namespace())
            }
            RefUpdate::Deleted { .. } | RefUpdate::Skipped { .. } => None,
        })
        .collect::<BTreeSet<_>>();

    for name in refnames {
        let canonical = match rules.canonical(name.clone(), repo) {
            Some(canonical) => canonical,
            None => continue,
        };

        let canonical = match canonical.find_objects() {
            Err(err) => {
                log::warn!(target: "worker", "Failed to find objects for canonical computation of `{name}`: {err}");
                continue;
            }
            Ok(canonical) => canonical,
        };

        match canonical.quorum() {
            Err(err) => {
                log::warn!(
                    target: "worker",
                    "Failed to calculate canonical reference `{name}`: {err}",
                );
                continue;
            }
            Ok(git::canonical::Quorum {
                refname, object, ..
            }) => {
                updated_refs.updated(refname, object.id());
            }
        }
    }
    repo.update_canonical_refs(
        crefs.symbolic(),
        updated_refs.iter().map(|(name, oid)| (name, *oid)),
        LOG_MESSAGE,
    )?;
    Ok(updated_refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use radicle::cob::issue::{self, cache::Issues as _};
    use radicle::crypto::{Signer as _, SigningKey};
    use radicle::test::{self, setup::NodeWithRepo};

    #[test]
    fn cache_tracks_pruned_and_restored_roots() {
        let alice = NodeWithRepo::default();
        let repo = &*alice.repo;
        let bob = SigningKey::mock(42);
        let mut db = cob::cache::StoreWriter::memory()
            .unwrap()
            .with_migrations(&alice.storage, cob::migrate::ignore)
            .unwrap();
        let issues = issue::Cache::reader(
            issue::Issues::open(repo, ReadOnly).unwrap(),
            db.clone().read_only(),
        );
        let mut store = issue::Cache::no_cache(repo, &bob).unwrap();
        let original = *store
            .create(cob::Title::new("Bug").unwrap(), "Details", &[], &[], [])
            .unwrap()
            .id();
        let oid = test::cob::as_tree_only(repo, &bob, *original);
        let id = oid.into();
        let mut change = |signer: &SigningKey, publish: bool| {
            let name =
                git::refs::storage::cob_with_namespace(signer.public_key(), &issue::TYPENAME, &id)
                    .to_ref_string();
            let update = if publish {
                test::cob::publish(repo, signer, &issue::TYPENAME, &id, oid);
                RefUpdate::Created { name, oid }
            } else {
                cob::object::Storage::remove(repo, signer.public_key(), &issue::TYPENAME, &id)
                    .unwrap();
                RefUpdate::Deleted { name, oid }
            };
            cache_cobs(&repo.id(), &[update], repo, &mut db).unwrap();
        };
        change(&alice.signer, true);
        let pruned = issues.get_with_reachability(&id).unwrap();
        assert!(pruned.object.is_none());
        assert_eq!(
            pruned.unreachable_authors,
            BTreeSet::from([*bob.public_key()])
        );
        change(&bob, true);
        let restored = issues.get_with_reachability(&id).unwrap();
        assert!(restored.object.is_some());
        assert!(restored.unreachable_authors.is_empty());
        change(&bob, false);
        assert_eq!(issues.get_with_reachability(&id).unwrap(), pruned);
        change(&alice.signer, false);
        assert_eq!(issues.list().unwrap().count(), 0);
    }
}
