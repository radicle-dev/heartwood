pub mod args;

use std::path::PathBuf;

use radicle::issue::cache::Issues as _;
use radicle::patch::cache::Patches as _;
use thiserror::Error;

use radicle::git::raw;
use radicle::identity::doc::RepoId;
use radicle::identity::doc::{self, GetPayload as _};
use radicle::node;
use radicle::node::policy;
use radicle::node::policy::Scope;
use radicle::node::{Handle as _, Node};
use radicle::prelude::*;
use radicle::rad;
use radicle::storage;
use radicle::storage::RemoteId;
use radicle::storage::{HasRepoId, IdentityDocError, RepositoryError};

use crate::commands::checkout;
use crate::commands::sync;
use crate::node::SyncSettings;
use crate::project;
use crate::terminal as term;
use crate::terminal::Element as _;

pub use args::Args;

pub fn run(args: Args, ctx: impl term::Context) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let profile = ctx.profile()?;
    let mut node = radicle::Node::new(profile.socket_from_env());

    if !node.is_running() {
        anyhow::bail!(
            "to clone a repository, your node must be running. To start it, run `rad node start`"
        );
    }

    let bare = args.bare;
    let rid = args.repo;

    let Success {
        working_copy: working,
        repository: repo,
        doc,
        project,
    } = clone(args, &mut node, &profile)?
        .print_or_success()
        .ok_or_else(|| anyhow::anyhow!("failed to clone {}", rid))?;
    let delegates = doc
        .delegates()
        .iter()
        .map(|d| **d)
        .filter(|id| id != profile.id())
        .collect::<Vec<_>>();

    let default_branch = repo.identity_doc()?.default_branch_name().ok();

    // Configure repository and setup tracking for repository delegates.
    radicle::git::configure_repository(&working)?;
    checkout::setup_remotes(
        project::SetupRemote {
            rid,
            tracking: default_branch,
            repo: &working,
            fetch: true,
        },
        &delegates,
        &profile,
    )?;

    let path = cwd.join(if bare {
        working.path()
    } else {
        working.workdir().unwrap()
    });

    term::success!(
        "Repository successfully cloned under {}",
        term::format::dim(path.display())
    );

    let mut info: term::Table<1, term::Line> = term::Table::new(term::TableOptions::bordered());

    if let Some(project) = project.as_ref() {
        info.push([term::format::bold(project.name()).into()]);
        info.push([term::format::italic(project.description()).into()]);
    }

    let issues = term::cob::issues(&profile, repo.as_ref())?.counts()?;
    let patches = term::cob::patches(&profile, repo.as_ref())?.counts()?;

    info.push([term::Line::spaced([
        term::format::tertiary(issues.open).into(),
        term::format::default("issues").into(),
        term::format::dim("·").into(),
        term::format::tertiary(patches.open).into(),
        term::format::default("patches").into(),
    ])]);
    info.print();

    term::info!(
        "Run {} to go to the repository directory.",
        term::format::command(format!(
            "cd {}",
            path.strip_prefix(&cwd).unwrap_or(&path).display()
        )),
    );

    Ok(())
}

#[derive(Error, Debug)]
enum CloneError {
    #[error("node: {0}")]
    Node(#[from] node::Error),
    #[error("checkout: {0}")]
    Checkout(#[from] rad::CheckoutError),
    #[error("no seeds found for {0}")]
    NoSeeds(RepoId),
    #[error("fetch: {0}")]
    Fetch(#[from] sync::FetchError),
    #[error("policy store: {0}")]
    PolicyStore(#[from] policy::store::Error),
}

struct Checkout {
    id: RepoId,
    remote: RemoteId,
    path: PathBuf,
    repository: storage::git::Repository,
    doc: Doc,
    project: Option<Project>,
    bare: bool,
}

impl Checkout {
    fn new(
        repository: storage::git::Repository,
        profile: &Profile,
        directory: Option<PathBuf>,
        bare: bool,
    ) -> Result<Self, CheckoutFailure> {
        let rid = repository.rid();
        let doc = repository
            .identity_doc()
            .map_err(|err| CheckoutFailure::Identity {
                rid,
                err: Box::new(err),
            })?;
        let proj = doc.project().transpose().ok().flatten();

        let path = directory.unwrap_or_else(|| {
            PathBuf::from(
                proj.as_ref()
                    .map(|project| project.name().to_owned())
                    .and_then(|name| {
                        if name.starts_with(".") {
                            term::warn!(
                                "The project name '{}' of the repository '{}' starts with '.' which might be interpreted as a hidden directory. Falling back to the repository ID as the target directory.",
                                name,
                                rid,
                            );
                            None
                        } else {
                            Some(name)
                        }
                    })
                    .unwrap_or_else(|| rid.to_string()),
            )
        });

        // N.b. fail if the path exists and is not empty
        if path.exists() && path.read_dir().map_or(true, |mut dir| dir.next().is_some()) {
            return Err(CheckoutFailure::Exists { rid, path });
        }

        Ok(Self {
            id: rid,
            remote: *profile.id(),
            path,
            repository,
            doc: doc.doc,
            project: proj,
            bare,
        })
    }

    fn destination(&self) -> &PathBuf {
        &self.path
    }

    fn run<S>(self, storage: &S) -> Result<CloneResult, rad::CheckoutError>
    where
        S: storage::ReadStorage,
    {
        let destination = self.destination().to_path_buf();
        // Checkout.
        let mut spinner = term::spinner(format!(
            "Creating checkout in ./{}..",
            term::format::tertiary(destination.display())
        ));
        match rad::checkout(self.id, &self.remote, self.path, storage, self.bare) {
            Err(err) => {
                spinner.message(format!(
                    "Failed to checkout in ./{}",
                    term::format::tertiary(destination.display())
                ));
                spinner.failed();
                Err(err)
            }
            Ok(working_copy) => {
                spinner.finish();
                Ok(CloneResult::Success(Success {
                    working_copy,
                    repository: Box::new(self.repository),
                    doc: self.doc,
                    project: self.project,
                }))
            }
        }
    }
}

fn clone(
    Args {
        repo: rid,
        directory,
        scope,
        sync,
        bare,
        ..
    }: Args,
    node: &mut Node,
    profile: &Profile,
) -> Result<CloneResult, CloneError> {
    let settings = SyncSettings::from(sync).with_profile(profile);

    let scope = match scope {
        Some(scope) => scope,
        None => profile
            .policies()?
            .seed_policy(&rid)?
            .scope()
            .unwrap_or(Scope::Followed),
    };

    // Seed repository.
    if node.seed(rid, scope)? {
        term::success!(
            "Seeding policy updated for {} with scope '{scope}'",
            term::format::tertiary(rid)
        );
    }

    let repo = match profile.storage.repository(rid) {
        Err(_) => {
            // N.b. We only need to reach 1 replica in order for a clone to be
            // considered successful.
            let settings = settings.replicas(node::sync::ReplicationFactor::must_reach(1));
            let result = sync::fetch(rid, settings, node, profile)?;
            match &result {
                node::sync::FetcherResult::TargetReached(_) => {
                    match profile.storage.repository(rid) {
                        Ok(repository) => repository,
                        Err(err) => return Ok(CloneResult::RepositoryMissing { rid, err }),
                    }
                }
                node::sync::FetcherResult::TargetError(failure) => {
                    return Err(handle_fetch_error(rid, failure));
                }
            }
        }
        Ok(repo) => repo,
    };

    perform_checkout(repo, profile, directory, bare).map_err(CloneError::Checkout)
}

fn perform_checkout(
    repository: storage::git::Repository,
    profile: &Profile,
    directory: Option<PathBuf>,
    bare: bool,
) -> Result<CloneResult, rad::CheckoutError> {
    Checkout::new(repository, profile, directory, bare).map_or_else(
        |failure| Ok(CloneResult::Failure(failure)),
        |checkout| checkout.run(&profile.storage),
    )
}

fn handle_fetch_error(id: RepoId, failure: &node::sync::fetch::TargetMissed) -> CloneError {
    term::warning(format!(
        "Failed to fetch from {} seed(s).",
        failure.progress().failed()
    ));
    for (node, reason) in failure.fetch_results().failed() {
        term::warning(format!(
            "{}: {}",
            term::format::node_id_human(node),
            term::format::yellow(reason),
        ))
    }
    CloneError::NoSeeds(id)
}

enum CloneResult {
    Success(Success),
    RepositoryMissing { rid: RepoId, err: RepositoryError },
    Failure(CheckoutFailure),
}

struct Success {
    working_copy: raw::Repository,
    repository: Box<storage::git::Repository>,
    doc: Doc,
    project: Option<Project>,
}

impl CloneResult {
    fn print_or_success(self) -> Option<Success> {
        match self {
            CloneResult::Success(success) => Some(success),
            CloneResult::RepositoryMissing { rid, err } => {
                term::error(format!(
                    "failed to find repository in storage after fetching: {err}"
                ));
                term::hint(format!(
                    "try `rad inspect {rid}` to see if the repository exists"
                ));
                None
            }
            CloneResult::Failure(failure) => {
                failure.print();
                None
            }
        }
    }
}

#[derive(Debug)]
pub enum CheckoutFailure {
    Identity {
        rid: RepoId,
        err: Box<IdentityDocError>,
    },
    Payload {
        rid: RepoId,
        err: doc::PayloadError,
    },
    Exists {
        rid: RepoId,
        path: PathBuf,
    },
}

impl CheckoutFailure {
    fn print(&self) {
        match self {
            CheckoutFailure::Identity { rid, err } => {
                term::error(format!(
                    "failed to get the identity document of {rid} after fetching: {err}"
                ));
                term::hint(format!(
                    "try `rad inspect {rid} --identity`, if this works then try `rad checkout {rid}`"
                ));
            }
            CheckoutFailure::Payload { rid, err } => {
                term::error(format!(
                    "failed to get the project payload of {rid} after fetching: {err}"
                ));
                term::hint(format!(
                    "try `rad inspect {rid} --payload`, if this works then try `rad checkout {rid}`"
                ));
            }
            CheckoutFailure::Exists { rid, path } => {
                term::error(format!(
                    "refusing to checkout repository to {}, since it already exists",
                    path.display()
                ));
                term::hint(format!("try `rad checkout {rid}` in a new directory"))
            }
        }
    }
}
