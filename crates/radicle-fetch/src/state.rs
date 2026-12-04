use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io;
use std::time::Instant;

use gix_protocol::Handshake;
use radicle::cob::{TypeName, TypedId, change::Storage as _, object};
use radicle::crypto::PublicKey;
use radicle::git::raw::ErrorExt as _;
use radicle::git::{Oid, fmt::Qualified, refs::storage::cob_with_namespace};
use radicle::identity::{Did, Doc, DocError, Identity};

use radicle::storage::git::Repository;
use radicle::storage::refs::{FeatureLevel, RefsAt};
use radicle::storage::{self, ReadRepository as _, WriteRepository as _};
use radicle::storage::{
    Remote, RemoteId, RemoteRepository, Remotes, ValidateRepository, Validations, git::Validation,
};

use crate::git::packfile::Keepfile;
use crate::git::refs::{Applied, Update};
use crate::git::repository;
use crate::sigrefs::SignedRefs;
use crate::stage;
use crate::stage::ProtocolStage;
use crate::transport::Finish;
use crate::{Allowed, git};
use crate::{Handle, refs, sigrefs};

/// The data size limit, 5Mb, while fetching the special refs,
/// i.e. `rad/id` and `rad/sigrefs`.
pub const DEFAULT_FETCH_SPECIAL_REFS_LIMIT: u64 = 1024 * 1024 * 5;
/// The data size limit, 5Gb, while fetching the data refs,
/// i.e. `refs/heads`, `refs/tags`, `refs/cobs`, etc.
pub const DEFAULT_FETCH_DATA_REFS_LIMIT: u64 = 1024 * 1024 * 1024 * 5;

pub mod error {
    use radicle::git::Oid;
    use radicle::prelude::PublicKey;
    use thiserror::Error;

    use crate::{git, git::repository, handle, sigrefs, stage, transport};

    #[derive(Debug, Error)]
    pub enum Step {
        #[error(transparent)]
        Layout(#[from] stage::error::Layout),
        #[error(transparent)]
        Prepare(#[from] stage::error::Prepare),
        #[error(transparent)]
        WantsHaves(#[from] stage::error::WantsHaves),
        #[error(transparent)]
        Transport(#[from] transport::Error),
    }

    #[derive(Debug, Error)]
    pub enum Protocol {
        #[error("failed to read COB refs before pruning")]
        CobRefs(#[from] radicle::storage::git::cob::ObjectsError),
        #[error(transparent)]
        Ancestry(#[from] repository::error::Ancestry),
        #[error(transparent)]
        Canonical(#[from] Canonical),
        #[error(transparent)]
        Discovery(#[from] radicle::identity::DiscoveryError),
        #[error("delegate '{remote}' has diverged 'rad/sigrefs': {current} -> {received}")]
        Diverged {
            remote: PublicKey,
            current: Oid,
            received: Oid,
        },
        #[error("canonical 'refs/rad/id' is missing")]
        MissingRadId,
        #[error("cloned identity {local} does not verify advertised identity {advertised}")]
        UnverifiedIdentity { advertised: Oid, local: Oid },
        #[error("could not set the local identity head: {0}")]
        Identity(#[from] radicle::storage::RepositoryError),
        #[error(transparent)]
        RefdbUpdate(#[from] repository::error::Update),
        #[error(transparent)]
        Resolve(#[from] repository::error::Resolve),
        #[error(transparent)]
        Refs(#[from] radicle::storage::refs::sigrefs::read::error::Read),
        #[error(transparent)]
        RemoteRefs(#[from] sigrefs::error::RemoteRefs),
        #[error("failed to get remote namespaces: {0}")]
        RemoteIds(#[source] radicle::git::raw::Error),
        #[error(transparent)]
        Step(#[from] Step),
        #[error(transparent)]
        Tracking(#[from] handle::error::Tracking),
        #[error(transparent)]
        Validation(#[from] radicle::storage::Error),
    }

    #[derive(Debug, Error)]
    pub enum Canonical {
        #[error(transparent)]
        Resolve(#[from] git::repository::error::Resolve),
        #[error(transparent)]
        Verified(#[from] radicle::identity::DocError),
        #[error("failed to verify `refs/rad/id`: {0}")]
        Graph(#[source] radicle::git::raw::Error),
    }
}

type IdentityTips = BTreeMap<PublicKey, Oid>;
type SigrefTips = BTreeMap<PublicKey, Oid>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FetchLimit {
    pub special: u64,
    pub refs: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Config {
    pub limit: FetchLimit,
    pub level_min: FeatureLevel,
}

impl Default for FetchLimit {
    fn default() -> Self {
        Self {
            special: DEFAULT_FETCH_SPECIAL_REFS_LIMIT,
            refs: DEFAULT_FETCH_DATA_REFS_LIMIT,
        }
    }
}

#[derive(Debug)]
pub enum FetchResult {
    Success {
        /// The set of applied changes to the reference store.
        applied: Applied<'static>,
        /// The set of namespaces that were fetched.
        remotes: BTreeSet<PublicKey>,
        /// Any validation errors that were found while fetching.
        validations: sigrefs::Validations,
    },
    Failed {
        /// The threshold that needed to be met.
        threshold: usize,
        /// The offending delegates.
        delegates: BTreeSet<PublicKey>,
        /// Validation errors that were found while fetching.
        validations: sigrefs::Validations,
    },
}

impl FetchResult {
    pub fn rejected(&self) -> impl Iterator<Item = &Update<'static>> {
        match self {
            Self::Success { applied, .. } => either::Either::Left(applied.rejected.iter()),
            Self::Failed { .. } => either::Either::Right(std::iter::empty()),
        }
    }

    #[must_use]
    pub fn is_success(&self) -> bool {
        std::matches!(self, Self::Success { .. })
    }
}

#[derive(Default)]
pub struct FetchState {
    /// In-memory refdb used to keep track of new updates without
    /// committing them to the real refdb until all validation has
    /// occurred.
    refs: git::mem::Refdb,
    /// Have we seen the `rad/id` reference?
    canonical_rad_id: Option<Oid>,
    /// Seen remote `rad/id` tips.
    ids: IdentityTips,
    /// Seen remote `rad/sigrefs` tips.
    sigrefs: SigrefTips,
    /// Seen reference tips, per remote.
    tips: BTreeMap<PublicKey, Vec<Update<'static>>>,
    /// The `.keep` files created during packfile transfers. They are kept
    /// within the state, so that when the state is dropped, it also attempts to
    /// delete the files to release the locks on the packfiles.
    keepfiles: Vec<Keepfile>,
}

fn cob_id(name: &Qualified) -> Option<TypedId> {
    let object = TypedId::from_qualified(name).ok()??;
    (name.as_str() == format!("refs/cobs/{object}")).then_some(object)
}

/// Git ancestry also includes resources and related commits. Only follow
/// COB parents, stopping as soon as we find the previous tip.
fn cob_fast_forward(repo: &Repository, typename: &TypeName, old: Oid, new: Oid) -> bool {
    if old == new {
        return true;
    }
    let mut pending = VecDeque::from([new]);
    let mut visited = HashSet::new();
    while let Some(id) = pending.pop_front() {
        if !visited.insert(id) {
            continue;
        }
        let Ok(entry) = repo.load(id) else {
            continue;
        };
        if entry.type_name() != typename {
            continue;
        }
        if id == old {
            return true;
        }
        pending.extend(entry.parents);
    }
    false
}

impl FetchState {
    /// Evaluate proposed identity tips before writing them. Losing a deciding
    /// vote can invalidate the local head even if no individual tip rewinds.
    fn preserve_identity(
        &mut self,
        repo: &Repository,
        local: Oid,
        remotes: &mut BTreeSet<PublicKey>,
    ) -> Result<(), error::Protocol> {
        use radicle::cob::identity::TYPENAME;

        let root = repo.identity_root()?.into();
        let refs = object::Storage::objects(repo, &TYPENAME, &root)?;
        let mut tips: BTreeMap<_, _> = refs.iter().map(|r| (r.name.clone(), r.target.id)).collect();
        let mut changed = BTreeSet::new();
        for (remote, updates) in &self.tips {
            let name = cob_with_namespace(remote, &TYPENAME, &root);
            for update in updates.iter().filter(|u| u.refname() == &name) {
                let name = name.to_ref_string();
                let modified = match update {
                    Update::Direct { target, .. } => tips.insert(name, *target) != Some(*target),
                    Update::Prune { .. } => tips.remove(&name).is_some(),
                };
                if modified {
                    changed.insert(*remote);
                }
            }
        }
        if changed.is_empty() {
            return Ok(());
        }
        let proposed = tips
            .into_iter()
            .map(|(name, id)| object::Reference {
                name,
                target: object::Commit { id },
            })
            .collect::<Vec<_>>()
            .into();
        let identity = object::collaboration::get_from_objects::<Identity, _>(
            repo, &TYPENAME, &root, &proposed,
        )
        .map_err(radicle::cob::store::Error::from)
        .map_err(storage::RepositoryError::from)?;
        if !identity.is_some_and(|id| id.object.revision(&local).is_some_and(|r| r.is_accepted())) {
            log::warn!(
                "Ignoring identity updates for {} that would discard local revision {local}",
                repo.id
            );
            // Keep each signed snapshot intact.
            for remote in changed {
                self.prune(&remote);
                remotes.remove(&remote);
            }
        }
        Ok(())
    }

    /// Keep the author refs needed for reachability from surviving COB refs.
    fn preserve_cob_refs(
        &mut self,
        repo: &Repository,
        local: PublicKey,
    ) -> Result<(), error::Protocol> {
        let mut affected = BTreeMap::new();
        for update in self.tips.values().flatten() {
            if let Update::Prune { name, .. } = update {
                let suffix = name.strip_namespace();
                if let Some(object) = cob_id(&suffix) {
                    affected.entry(suffix).or_insert((object, Vec::new()));
                }
            }
        }
        if affected.is_empty() {
            return Ok(());
        }

        // Overlay all validated updates at once. Neither a deleted tip
        // nor the old target of a replaced ref should protect a deletion.
        let mut changed = HashSet::new();
        for update in self.tips.values().flatten() {
            let name = update.refname();
            if let Some((_, tips)) = affected.get_mut(&name.strip_namespace()) {
                changed.insert(name.as_str());
                if let Update::Direct { target, .. } = update {
                    tips.push(*target);
                }
            }
        }

        let mut keep = BTreeSet::new();
        for (TypedId { type_name, id }, mut tips) in affected.into_values() {
            let refs = object::Storage::objects(repo, &type_name, &id)?;
            let draft = radicle::git::refs::storage::draft::cob(&local, &type_name, &id);
            match repo.reference_oid(&local, &draft.strip_namespace()) {
                Ok(tip) => tips.push(tip),
                Err(err) if err.is_not_found() => {}
                Err(err) => return Err(radicle::storage::git::cob::ObjectsError::from(err).into()),
            }
            tips.extend(
                refs.iter()
                    .filter(|r| !changed.contains(r.name.as_str()))
                    .map(|r| r.target.id),
            );
            for author in object::info::required_authors(repo, &type_name, &id, &refs, &tips) {
                keep.insert(cob_with_namespace(&author, &type_name, &id));
            }
        }
        for updates in self.tips.values_mut() {
            updates.retain(|up| !matches!(up, Update::Prune { name, .. } if keep.contains(name)));
        }
        Ok(())
    }

    /// Remove all tips associated with this `remote` in the
    /// `FetchState`.
    pub fn prune(&mut self, remote: &PublicKey) {
        self.ids.remove(remote);
        self.sigrefs.remove(remote);
        self.tips.remove(remote);
    }

    pub fn canonical_rad_id(&self) -> Option<&Oid> {
        self.canonical_rad_id.as_ref()
    }

    /// Update the in-memory refdb with the given updates while also
    /// keeping track of the updates in [`FetchState::tips`].
    pub fn update_all<'a, I>(&mut self, other: I) -> Applied<'a>
    where
        I: IntoIterator<Item = (PublicKey, Vec<Update<'a>>)>,
    {
        let mut ap = Applied::default();
        for (remote, ups) in other {
            for up in &ups {
                ap.append(&mut self.refs.update(Some(up.clone())));
            }
            let mut ups = ups
                .into_iter()
                .map(|up| up.into_owned())
                .collect::<Vec<_>>();
            self.tips
                .entry(remote)
                .and_modify(|tips| tips.append(&mut ups))
                .or_insert(ups);
        }
        ap
    }

    pub(crate) fn as_cached<'a, Repo: AsRef<Repository>, Read: io::Read, Write: Finish>(
        &'a mut self,
        handle: &'a mut Handle<Repo, Read, Write>,
    ) -> Cached<'a, Repo, Read, Write> {
        Cached {
            handle,
            state: self,
        }
    }
}

impl FetchState {
    /// Perform the ls-refs and fetch for the given `step`. The result
    /// of these processes is kept track of in the internal state.
    pub(super) fn run_stage(
        &mut self,
        handle: &mut Handle<impl AsRef<Repository>, impl io::Read, impl Finish>,
        handshake: &Handshake,
        step: &impl ProtocolStage,
    ) -> Result<BTreeSet<PublicKey>, error::Step> {
        let refs = match step.ls_refs() {
            Some(refs) => handle
                .transport
                .ls_refs(refs, handshake)?
                .into_iter()
                .filter_map(|r| step.ref_filter(r))
                .collect::<Vec<_>>(),
            None => vec![],
        };
        log::trace!("Received refs {refs:#?}");
        step.pre_validate(&refs)?;

        let wants_haves = step.wants_haves(handle.repository(), &refs)?;
        if !wants_haves.wants.is_empty() {
            let keepfile =
                handle
                    .transport
                    .fetch(wants_haves, handle.interrupt.clone(), handshake)?;
            self.keepfiles.extend(keepfile);
        } else {
            log::trace!("Nothing to fetch")
        };

        let mut fetched = BTreeSet::new();
        for r in &refs {
            match &r.name {
                refs::ReceivedRefname::Namespaced { remote, suffix } => {
                    fetched.insert(*remote);
                    if let Some(rad) = suffix.as_ref().left() {
                        match rad {
                            refs::Special::Id => {
                                self.ids.insert(*remote, r.tip);
                            }

                            refs::Special::SignedRefs => {
                                self.sigrefs.insert(*remote, r.tip);
                            }
                        }
                    }
                }
                refs::ReceivedRefname::RadId => self.canonical_rad_id = Some(r.tip),
            }
        }

        let up = step.prepare_updates(self, handle.repository(), &refs)?;
        self.update_all(up.tips);

        Ok(fetched)
    }

    /// Fetch the set of special refs, depending on `refs_at`.
    ///
    /// If `refs_at` is `Some`, then run the [`SigrefsAt`] stage,
    /// which specifically fetches `rad/sigrefs` which are listed in
    /// `refs_at`.
    ///
    /// If `refs_at` is `None`, then run the [`SpecialRefs`] stage,
    /// which fetches `rad/sigrefs` and `rad/id` from all tracked and
    /// delegate peers (scope dependent).
    ///
    /// The resulting [`sigrefs::RemoteRefs`] will be the set of
    /// `rad/sigrefs` of the fetched remotes.
    #[allow(clippy::too_many_arguments)]
    fn run_special_refs(
        &mut self,
        handle: &mut Handle<impl AsRef<Repository>, impl io::Read, impl Finish>,
        handshake: &Handshake,
        delegates: BTreeSet<PublicKey>,
        threshold: usize,
        limit: &FetchLimit,
        remote: PublicKey,
        refs_at: Option<Vec<RefsAt>>,
        mut discovered: HashSet<PublicKey>,
    ) -> Result<sigrefs::RemoteRefs, error::Protocol> {
        let remotes: Vec<_> = match refs_at {
            Some(refs_at) => {
                for r in &refs_at {
                    discovered.remove(&r.remote);
                }
                let sigrefs_at = stage::SigrefsAt {
                    remote,
                    delegates,
                    refs_at,
                    discovered,
                    blocked: handle.blocked.clone(),
                    limit: limit.special,
                };
                log::trace!("{sigrefs_at:?}");
                let fetched = self.run_stage(handle, handshake, &sigrefs_at)?;

                let additional = fetched
                    .into_iter()
                    .filter(|id| sigrefs_at.discovered.contains(id));
                sigrefs_at
                    .refs_at
                    .iter()
                    .map(|r| r.remote)
                    .chain(additional)
                    .collect()
            }
            None => {
                let mut allowed = handle.allowed();
                match &mut allowed {
                    Allowed::All => {
                        debug_assert!(discovered.is_empty());
                        log::trace!("Fetching all namespaces");
                    }
                    Allowed::Followed { remotes } => {
                        discovered.retain(|id| !delegates.contains(id) && !remotes.contains(id));
                        log::trace!(
                            "Followed nodes {remotes:?}, discovered namespaces {discovered:?}"
                        );
                        remotes.extend(discovered);
                    }
                }
                let special_refs = stage::SpecialRefs {
                    blocked: handle.blocked.clone(),
                    remote,
                    delegates,
                    followed: allowed,
                    threshold,
                    limit: limit.special,
                };
                log::trace!("{special_refs:?}");
                let fetched = self.run_stage(handle, handshake, &special_refs)?;

                fetched.into_iter().chain(special_refs.delegates).collect()
            }
        };

        Ok(remotes
            .into_iter()
            .map(|remote| (remote, self.as_cached(handle).load(&remote)))
            .collect())
    }

    pub(super) fn verify_clone(&self, repo: &Repository) -> Result<(), error::Protocol> {
        let advertised = *self
            .canonical_rad_id()
            .ok_or(error::Protocol::MissingRadId)?;
        let local = repo.set_identity_head()?;
        if repo.identity_doc_at(advertised).is_err() {
            return Err(error::Protocol::UnverifiedIdentity { advertised, local });
        }
        if advertised != local {
            log::warn!(
                "Ignoring older advertised identity {advertised} for {}, using verified identity {local}",
                repo.id
            );
        }
        Ok(())
    }

    /// The finalization of the protocol exchange is as follows:
    ///
    ///   1. Load the canonical `rad/id` to use as the anchor for
    ///      getting the delegates of the identity.
    ///   2. Calculate the trusted set of peers for fetching from.
    ///   3. Fetch the special references, i.e. `rad/id` and `rad/sigrefs`.
    ///   4. Load the signed references, where these signed references
    ///      must be cryptographically verified for delegates,
    ///      otherwise they are discarded for non-delegates.
    ///   5. Fetch the data references, i.e. references found in
    ///      `rad/sigrefs`.
    ///   6. Validate the fetched references for delegates and
    ///      non-delegates, pruning any invalid remotes from the set
    ///      of updating tips.
    ///   7. Apply the valid tips, iff no delegates failed validation.
    ///   8. Signal to the other side that the process has completed.
    pub(super) fn run(
        &mut self,
        handle: &mut Handle<impl AsRef<Repository>, impl io::Read, impl Finish>,
        handshake: &Handshake,
        config: Config,
        remote: PublicKey,
        refs_at: Option<Vec<RefsAt>>,
    ) -> Result<FetchResult, error::Protocol> {
        let start = Instant::now();
        // N.b. we always fetch the `rad/id` since our delegate set
        // might be further ahead than theirs, e.g. we are the
        // deciding vote on adding a delegate.
        self.run_stage(
            handle,
            handshake,
            &stage::CanonicalId {
                remote,
                limit: config.limit.special,
            },
        )?;
        log::debug!("Fetched rad/id ({}ms)", start.elapsed().as_millis());

        // N.b. The error case here should not happen. In the case of
        // a `clone` we have asked for refs/rad/id and ensured it was
        // fetched. In the case of `pull` the repository should have
        // the refs/rad/id set.
        let cache = self.as_cached(handle);
        let local = cache
            .refname_to_id(refs::REFS_RAD_ID.clone())
            .map_err(error::Canonical::from)?;
        let head = cache
            .canonical_head(local)?
            .ok_or(error::Protocol::MissingRadId)?;
        let anchor = cache.verified(head).map_err(error::Canonical::from)?;

        let is_delegate = anchor.is_delegate(&Did::from(handle.local()));
        // TODO: not sure we should allow to block *any* peer from the
        // delegate set. We could end up ignoring delegates.
        let delegates = anchor
            .delegates()
            .iter()
            .filter(|id| !handle.is_blocked(id))
            .map(|did| PublicKey::from(*did))
            .collect::<BTreeSet<_>>();

        log::trace!("Identity delegates {delegates:?}");

        let mut discovered = HashSet::new();
        if refs_at.is_some() || matches!(handle.allowed, Allowed::Followed { .. }) {
            let repo = handle.repository();
            for id in Identity::discover_namespaces(repo, head, local)? {
                if !handle.is_blocked(&id) {
                    discovered.insert(id);
                } else if &id != handle.local() {
                    log::warn!(
                        "Skipping blocked namespace {id}. Cloning or fetching {} may fail without its identity operations.",
                        repo.id
                    );
                }
            }
        }

        // The local peer does not need to count towards the threshold
        // since they must be valid already.
        let threshold = if is_delegate {
            anchor.threshold() - 1
        } else {
            anchor.threshold()
        };
        let signed_refs = self.run_special_refs(
            handle,
            handshake,
            delegates.clone(),
            threshold,
            &config.limit,
            remote,
            refs_at,
            discovered,
        )?;

        log::debug!(
            "Fetched data for {} remote(s) ({}ms)",
            signed_refs.len(),
            start.elapsed().as_millis()
        );

        let data_refs = stage::DataRefs::new(signed_refs);
        let fetched = self.run_stage(handle, handshake, &data_refs)?;
        log::debug!(
            "Fetched data refs for {} remotes ({}ms)",
            fetched.len(),
            start.elapsed().as_millis()
        );

        // N.b. signal to exit the upload-pack sequence
        // We're finished fetching on this side, and all that's left
        // is validation.
        match handle.transport.done() {
            Ok(()) => log::debug!("Sent done signal to remote {remote}"),
            Err(err) => {
                log::debug!("Failed to signal EOF to {remote}: {err}")
            }
        }

        // Run validation of signed refs, pruning any offending
        // remotes from the tips, thus not updating the production Git
        // repository.
        let mut failures = sigrefs::Validations::default();

        let signed_refs = data_refs.into_inner();

        // We may prune fetched remotes, so we keep track of
        // non-pruned, fetched remotes here.
        let mut remotes = BTreeSet::new();

        // The valid delegates start with all delegates that this peer
        // currently has valid references for
        let mut valid_delegates = handle
            .repository()
            .remote_ids()
            .map_err(error::Protocol::RemoteIds)?
            .filter_map(|id| id.ok())
            .filter(|id| delegates.contains(id))
            .collect::<BTreeSet<_>>();
        let mut failed_delegates = BTreeSet::new();

        // TODO(finto): this might read better if it got its own
        // private function.
        for (remote, refs) in signed_refs {
            if handle.is_blocked(&remote) {
                log::trace!("Skipping blocked remote {remote}");
                continue;
            }

            match (refs, delegates.contains(&remote)) {
                (Ok(None), false) => {
                    log::debug!("Pruning non-delegate {remote} tips, missing 'rad/sigrefs'");
                    failures.push(sigrefs::Validation::MissingRadSigRefs(remote));
                    self.prune(&remote);
                }
                (Ok(None), true) => {
                    log::debug!("Pruning delegate {remote} tips, missing 'rad/sigrefs'");
                    failures.push(sigrefs::Validation::MissingRadSigRefs(remote));
                    self.prune(&remote);
                    // This delegate has removed their `rad/sigrefs`.
                    // Technically, we can continue with their
                    // previous `rad/sigrefs` but if this occurs with
                    // enough delegates also failing validation we
                    // would rather surface the issue and fail the fetch.
                    valid_delegates.remove(&remote);
                    failed_delegates.insert(remote);
                }
                (Err(err), _) => {
                    log::debug!("Pruning {remote} tips due to: {err}");
                    self.prune(&remote);
                    valid_delegates.remove(&remote);
                    failed_delegates.insert(remote);
                    failures.push(sigrefs::Validation::Read {
                        remote,
                        source: err,
                    });
                }
                (Ok(Some(refs)), delegate) if refs.feature_level() < config.level_min => {
                    log::debug!(
                        "Pruning {remote} tips due to insufficient feature level '{}' < '{}'",
                        refs.feature_level(),
                        config.level_min
                    );

                    failures.push(sigrefs::Validation::InsufficientFeatureLevel {
                        remote,
                        actual: refs.feature_level(),
                        minimum: config.level_min,
                    });

                    if delegate {
                        valid_delegates.remove(&remote);
                        failed_delegates.insert(remote);
                    }

                    self.prune(&remote);
                }
                (Ok(Some(refs)), false) => {
                    let level_reachable = refs.feature_level();

                    match SignedRefs::load(remote, handle.repository()) {
                        Ok(Some(SignedRefs { at, .. })) => {
                            // Prune non-delegates if they're behind or
                            // diverged. A diverged case is non-fatal for
                            // delegates.
                            if matches!(
                                repository::ancestry(handle.repository(), at, refs.at)?,
                                repository::Ancestry::Behind | repository::Ancestry::Diverged
                            ) {
                                self.prune(&remote);
                                continue;
                            }
                        }
                        Err(radicle::storage::refs::sigrefs::read::error::Read::Downgrade {
                            levels,
                            actual,
                            ..
                        }) => {
                            let level_required = levels.max();
                            if level_reachable >= level_required {
                                log::info!(
                                    "Non-delegate {remote} has downgraded history, currently stuck at '{actual}', expects to be upgraded to '{level_required}' and will be upgraded to '{level_reachable}'."
                                )
                            } else {
                                log::debug!(
                                    "Non-delegate {remote} has downgraded history, currently stuck at '{actual}', expects to be upgraded to '{level_required}' but only level '{level_reachable}' was advertised."
                                );
                                self.prune(&remote);
                                continue;
                            }
                        }
                        Err(err) => return Err(error::Protocol::Refs(err)),
                        Ok(None) => {
                            // We see signed references for this non-delegate for the first time.
                        }
                    }

                    let cache = self.as_cached(handle);
                    if let Some(warns) = sigrefs::validate(&cache, refs)?.as_mut() {
                        log::debug!(
                            "Pruning non-delegate {remote} tips, due to validation failures"
                        );
                        self.prune(&remote);
                        failures.append(warns);
                    } else {
                        remotes.insert(remote);
                    }
                }
                (Ok(Some(refs)), true) => {
                    let level_reachable = refs.feature_level();

                    match SignedRefs::load(remote, handle.repository()) {
                        Ok(Some(SignedRefs { at, .. })) => {
                            let ancestry = repository::ancestry(handle.repository(), at, refs.at)?;
                            if matches!(ancestry, repository::Ancestry::Behind) {
                                log::trace!(
                                    "Advertised `rad/sigrefs` {} is behind {at} for {remote}",
                                    refs.at
                                );
                                self.prune(&remote);
                                continue;
                            } else if matches!(ancestry, repository::Ancestry::Diverged) {
                                return Err(error::Protocol::Diverged {
                                    remote,
                                    current: at,
                                    received: refs.at,
                                });
                            }
                        }
                        Err(radicle::storage::refs::sigrefs::read::error::Read::Downgrade {
                            levels,
                            actual,
                            ..
                        }) => {
                            let level_required = levels.max();
                            if level_reachable >= level_required {
                                log::info!(
                                    "Delegate {remote} has downgraded history, currently stuck at '{actual}', expects to be upgraded to '{level_required}' and will be upgraded to '{level_reachable}'."
                                )
                            } else {
                                log::info!(
                                    "Delegate {remote} has downgraded history, currently stuck at '{actual}', expects to be upgraded to '{level_required}' but only level '{level_reachable}' was advertised."
                                );
                                self.prune(&remote);
                                continue;
                            }
                        }
                        Err(err) => return Err(error::Protocol::Refs(err)),
                        Ok(None) => {
                            // We see signed references for this delegate for the first time.
                        }
                    }

                    let cache = self.as_cached(handle);
                    let mut fails =
                        sigrefs::validate(&cache, refs)?.unwrap_or(Validations::default());
                    if !fails.is_empty() {
                        log::debug!("Pruning delegate {remote} tips, due to validation failures");
                        self.prune(&remote);
                        valid_delegates.remove(&remote);
                        failed_delegates.insert(remote);
                        failures.append(&mut fails)
                    } else {
                        valid_delegates.insert(remote);
                        remotes.insert(remote);
                    }

                    if level_reachable < FeatureLevel::LATEST {
                        log::warn!(
                            "Delegate {remote} is on feature level '{level_reachable}' which is lower than '{}', they should consider upgrading Radicle.",
                            FeatureLevel::LATEST
                        )
                    }
                }
            }
        }
        log::debug!(
            "Validated {} remote(s) ({}ms)",
            remotes.len(),
            start.elapsed().as_millis()
        );

        // N.b. only apply to Git repository if there are enough valid
        // delegates that pass the threshold.
        if valid_delegates.len() >= threshold {
            if let Some(local) = local {
                self.preserve_identity(handle.repository(), local, &mut remotes)?;
            }
            self.preserve_cob_refs(handle.repository(), *handle.local())?;
            let applied = repository::update(
                handle.repository(),
                self.tips
                    .clone()
                    .into_values()
                    .flat_map(|ups| ups.into_iter()),
            )?;
            log::debug!("Applied updates ({}ms)", start.elapsed().as_millis());
            Ok(FetchResult::Success {
                applied,
                remotes,
                validations: failures,
            })
        } else {
            log::debug!(
                "Fetch failed: {} failure(s) ({}ms)",
                failures.len(),
                start.elapsed().as_millis()
            );
            Ok(FetchResult::Failed {
                threshold,
                delegates: failed_delegates,
                validations: failures,
            })
        }
    }
}

/// A cached version of [`Handle`] by using the underlying
/// [`FetchState`]'s data for performing lookups.
pub(crate) struct Cached<'a, Repo: AsRef<Repository>, Read: io::Read, Write: Finish> {
    handle: &'a mut Handle<Repo, Read, Write>,
    state: &'a mut FetchState,
}

impl<Repo: AsRef<Repository>, Read: io::Read, Write: Finish> Cached<'_, Repo, Read, Write> {
    /// Resolves `refname` to its [`ObjectId`] by first looking at the
    /// [`FetchState`] and falling back to the [`Handle::refdb`].
    pub fn refname_to_id<'b, N>(
        &self,
        refname: N,
    ) -> Result<Option<Oid>, repository::error::Resolve>
    where
        N: Into<Qualified<'b>>,
    {
        let refname = refname.into();
        match self.state.refs.refname_to_id(refname.clone()) {
            None => repository::refname_to_id(self.handle.repository(), refname),
            Some(oid) => Ok(Some(oid)),
        }
    }

    /// Get the `rad/id` found in the [`FetchState`].
    pub fn canonical_rad_id(&self) -> Option<Oid> {
        self.state.canonical_rad_id().copied()
    }

    pub fn verified(&self, head: Oid) -> Result<Doc, DocError> {
        self.handle.verified(head)
    }

    /// Choose the `refs/rad/id` head for verification and delegate discovery.
    ///
    /// There are two candidate namespaces:
    ///
    ///   1. Of the fetching node.
    ///   2. Of the node being fetched from.
    ///
    /// Both might be unset, in this case [`None`] is returned.
    ///
    /// If exactly one of the two is set, it is used.
    ///
    /// Otherwise, the ahead/behind relationship between the two candidates
    /// is checked, and (2.) is used if it is ahead of (1.).
    pub fn canonical_head(&self, tip: Option<Oid>) -> Result<Option<Oid>, error::Canonical> {
        let cached_tip = self.canonical_rad_id();

        let oid = match (tip, cached_tip) {
            (None, None) => {
                return Ok(None);
            }
            (Some(oid), None) | (None, Some(oid)) => oid,
            (Some(repository), Some(cached)) => {
                let repo = self.handle.repository();
                match repo
                    .backend
                    .graph_ahead_behind(repository.into(), cached.into())
                {
                    Ok((0, _)) => cached,
                    Ok((_, behind)) => {
                        let reason = if behind == 0 { "older" } else { "divergent" };
                        log::warn!(
                            "Ignoring {reason} advertised identity {cached} for {}, keeping {repository}",
                            repo.id
                        );
                        repository
                    }
                    Err(err) if err.code() == radicle::git::raw::ErrorCode::NotFound => repository,
                    Err(err) => {
                        return Err(error::Canonical::Graph(err));
                    }
                }
            }
        };

        Ok(Some(oid))
    }

    pub fn load(
        &self,
        remote: &PublicKey,
    ) -> Result<Option<SignedRefs>, radicle::storage::refs::sigrefs::read::error::Read> {
        match self.state.sigrefs.get(remote) {
            None => SignedRefs::load(*remote, self.handle.repository()),
            Some(tip) => SignedRefs::load_at(*tip, *remote, self.handle.repository()),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn inspect(&self) {
        self.state.refs.inspect()
    }
}

impl<Repo: AsRef<Repository>, Read: io::Read, Write: Finish> RemoteRepository
    for Cached<'_, Repo, Read, Write>
{
    fn remote(&self, remote: &RemoteId) -> Result<Remote, storage::refs::Error> {
        // N.b. this is unused so we just delegate to the underlying
        // repository for a correct implementation.
        self.handle.repository().remote(remote)
    }

    fn remotes(&self) -> Result<Remotes, storage::refs::Error> {
        self.state
            .sigrefs
            .keys()
            .map(|id| self.remote(id).map(|remote| (*id, remote)))
            .collect::<Result<_, _>>()
    }

    fn remote_refs_at(&self) -> Result<Vec<RefsAt>, storage::refs::Error> {
        self.handle.repository().remote_refs_at()
    }
}

impl<Repo: AsRef<Repository>, Read: io::Read, Write: Finish> ValidateRepository
    for Cached<'_, Repo, Read, Write>
{
    // N.b. we don't verify the `rad/id` of each remote since they may
    // not have a reference to the COB if they have not interacted
    // with it.
    fn validate_remote(&self, remote: &Remote) -> Result<Validations, storage::Error> {
        // Contains a copy of the signed refs of this remote.
        let mut signed = BTreeMap::from((*remote.refs).clone());
        let mut validations = Validations::default();
        let mut has_sigrefs = false;

        // Check all repository references, making sure they are present in the signed refs map.
        for (refname, oid) in self.state.refs.references_of(&remote.id()) {
            // Skip validation of the signed refs branch, as it is not part of `Remote`.
            if refname == storage::refs::SIGREFS_BRANCH.to_ref_string() {
                has_sigrefs = true;
                continue;
            }
            if let Some(signed_oid) = signed.remove(&refname) {
                if oid != signed_oid {
                    validations.push(Validation::MismatchedRef {
                        remote: remote.id(),
                        refname,
                        expected: signed_oid,
                        actual: oid,
                    });
                } else if let Some(name) = refname.qualified()
                    && let Some(object) = cob_id(&name)
                {
                    // Reject the whole signed snapshot before any refs are
                    // applied. Deletions are handled by preserve_cob_refs.
                    let repo = self.handle.repository();
                    let current = match repo.reference_oid(&remote.id(), &name) {
                        Ok(oid) => oid,
                        Err(err) if err.is_not_found() => continue,
                        Err(err) => return Err(err.into()),
                    };
                    if !cob_fast_forward(repo, &object.type_name, current, oid) {
                        let failure = Validation::NonFastForwardCob {
                            remote: remote.id(),
                            refname,
                            current,
                            received: oid,
                        };
                        log::warn!("{failure}");
                        validations.push(failure);
                    }
                }
            } else {
                validations.push(Validation::UnsignedRef(refname));
            }
        }

        if !has_sigrefs {
            validations.push(Validation::MissingRadSigRefs(remote.id()));
        }

        // The refs that are left in the map, are ones that were signed, but are not
        // in the repository. If any are left, bail.
        for (name, _) in signed.into_iter() {
            validations.push(Validation::MissingRef {
                refname: name,
                remote: remote.id(),
            });
        }

        Ok(validations)
    }
}

#[cfg(test)]
mod tests {
    use radicle::crypto::Signer as _;
    use radicle::test::{fixtures, setup::NodeWithRepo};

    use super::*;
    use crate::refs::{ReceivedRef, ReceivedRefname};

    /// A peer may still advertise an invalid revision that was repaired since.
    #[test]
    fn canonical_id_accepts_invalid_payload() {
        let NodeWithRepo { node, repo } = NodeWithRepo::default();
        let mut identity = Identity::load_mut(&*repo, &node.signer).unwrap();
        let valid = identity.doc().clone();
        let invalid = fixtures::propose_invalid_project_name(&mut identity, &node.signer, &valid);
        let repaired = identity
            .update("Fix name".parse().unwrap(), "", &valid)
            .unwrap();
        assert_eq!(repo.set_identity_head().unwrap(), repaired);
        assert_eq!(repo.identity_doc().unwrap().doc, valid);

        let state = FetchState {
            canonical_rad_id: Some(invalid),
            ..FetchState::default()
        };
        let stage = stage::CanonicalId {
            remote: *node.signer.public_key(),
            limit: DEFAULT_FETCH_SPECIAL_REFS_LIMIT,
        };
        let refs = [ReceivedRef::new(invalid, ReceivedRefname::RadId)];
        if let Err(err) = stage.prepare_updates(&state, &repo, &refs) {
            panic!("an advertised invalid payload must not abort the fetch: {err}");
        }
    }
}
