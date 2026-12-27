#![allow(clippy::too_many_arguments)]
pub mod fetch;

use std::io;

use radicle::identity::RepoId;
use radicle::node::Event;
use radicle::prelude::NodeId;
use radicle::storage::refs::RefsAt;

use radicle::node::events::Emitter;

/// Error returned by fetch.
#[derive(thiserror::Error, Debug)]
pub enum FetchError {
    #[error("the 'git fetch' command failed with exit code '{code}'")]
    CommandFailed { code: i32 },
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Fetch(#[from] fetch::error::Fetch),
    #[error(transparent)]
    Handle(#[from] fetch::error::Handle),
    #[error(transparent)]
    Storage(#[from] radicle::storage::Error),
    #[error(transparent)]
    PolicyStore(#[from] radicle::node::policy::store::Error),
    #[error(transparent)]
    Policy(#[from] radicle_fetch::policy::error::Policy),
    #[error(transparent)]
    Blocked(#[from] radicle_fetch::policy::error::Blocked),
}

impl FetchError {
    /// Check if it's a timeout error.
    #[must_use]
    pub fn is_timeout(&self) -> bool {
        matches!(self, FetchError::Io(e) if e.kind() == io::ErrorKind::TimedOut)
    }
}

/// Error returned by fetch responder.
#[derive(thiserror::Error, Debug)]
pub enum UploadError {
    #[error("error parsing git command packet-line: {0}")]
    PacketLine(io::Error),
    #[error("error while performing git upload-pack: {0}")]
    UploadPack(io::Error),
    #[error(transparent)]
    Authorization(#[from] AuthorizationError),
}

impl UploadError {
    /// Check if it's an end-of-file error.
    #[must_use]
    pub fn is_eof(&self) -> bool {
        matches!(self, UploadError::UploadPack(e) if e.kind() == io::ErrorKind::UnexpectedEof)
    }
}

#[derive(thiserror::Error, Debug)]
pub enum AuthorizationError {
    #[error("{0} is not authorized to fetch {1}")]
    Unauthorized(NodeId, RepoId),
    #[error(transparent)]
    PolicyStore(#[from] radicle::node::policy::store::Error),
    #[error(transparent)]
    Repository(#[from] radicle::storage::RepositoryError),
    #[error(transparent)]
    IdentityDoc(#[from] radicle::storage::IdentityDocError),
}

/// What a successful fetch should accomplish for the local repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchPurpose {
    /// Synchronize a repository with a seed.
    Sync,
    /// Recover an identity that failed verification at startup.
    RepairIdentity,
}

/// An outgoing fetch, assembled when the fetcher starts it.
#[derive(Debug, Clone)]
pub struct FetchJob {
    /// Repository to fetch.
    pub rid: RepoId,
    /// Peer to fetch from.
    pub remote: NodeId,
    /// Specific signed refs to fetch, or all allowed refs if `None`.
    pub refs_at: Option<Vec<RefsAt>>,
    /// Configuration for the fetch protocol.
    pub config: radicle_fetch::Config,
    /// Purpose of this fetch for the local node.
    pub purpose: FetchPurpose,
}

/// Fetch request sent to a worker thread.
#[derive(Debug, Clone)]
pub enum FetchRequest {
    Initiator(FetchJob),
    Responder {
        /// Remote peer we are interacting with.
        remote: NodeId,
        /// Reporter for upload-pack progress.
        emitter: Emitter<Event>,
    },
}

impl FetchRequest {
    #[must_use]
    pub fn remote(&self) -> NodeId {
        match self {
            Self::Initiator(job) => job.remote,
            Self::Responder { remote, .. } => *remote,
        }
    }
}

/// Fetch result of an upload or fetch.
#[derive(Debug)]
pub enum FetchResult {
    Initiator {
        /// Repo fetched.
        rid: RepoId,
        /// Fetch result, including remotes fetched.
        result: Box<Result<fetch::FetchResult, FetchError>>,
    },
    Responder {
        /// Repo requested.
        rid: Option<RepoId>,
        /// Upload result.
        result: Result<(), UploadError>,
    },
}
