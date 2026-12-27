// Copyright © 2022 The Radicle Link Contributors

use std::collections::BTreeSet;

use did::Did;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Create {
    #[error(transparent)]
    Evaluate(Box<dyn std::error::Error + Send + Sync + 'static>),
    #[error(transparent)]
    #[cfg(feature = "git2")]
    CreateChange(#[from] crate::backend::git::change::error::Create),
    #[error("failed to updated references for during object creation: {err}")]
    Refs {
        #[source]
        err: Box<dyn std::error::Error + Send + Sync + 'static>,
    },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("signer must belong to the author")]
    SignerIsNotAuthor,
}

impl Create {
    pub(crate) fn evaluate(err: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Evaluate(Box::new(err))
    }
}

#[derive(Debug, Error)]
#[error("failed to remove object: {err}")]
pub struct Remove {
    #[source]
    pub(crate) err: Box<dyn std::error::Error + Send + Sync + 'static>,
}

/// The object cannot be evaluated because its root was pruned.
#[derive(Debug, Error)]
#[error(
    "{id}: its root was pruned. Try fetching these namespaces: {}",
    .authors.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
)]
pub struct PrunedRoot {
    id: crate::ObjectId,
    authors: BTreeSet<Did>,
}

impl PrunedRoot {
    pub(super) fn new(id: crate::ObjectId, authors: BTreeSet<Did>) -> Self {
        Self { id, authors }
    }

    /// The object whose root was pruned.
    #[must_use]
    pub fn id(&self) -> &crate::ObjectId {
        &self.id
    }

    /// Authors whose signed refs may establish reachability.
    #[must_use]
    pub fn authors(&self) -> &BTreeSet<Did> {
        &self.authors
    }
}

#[derive(Debug, Error)]
pub enum Retrieve {
    #[error(transparent)]
    Evaluate(Box<dyn std::error::Error + Send + Sync + 'static>),
    #[error(transparent)]
    #[cfg(feature = "git2")]
    Git(#[from] git2::Error),
    #[error("failed to get references during object retrieval: {err}")]
    Refs {
        #[source]
        err: Box<dyn std::error::Error + Send + Sync + 'static>,
    },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Retrieve {
    pub(crate) fn evaluate(err: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Evaluate(Box::new(err))
    }
}

#[derive(Debug, Error)]
pub enum Update {
    #[error(transparent)]
    Evaluate(Box<dyn std::error::Error + Send + Sync + 'static>),
    #[error("no object found")]
    NoSuchObject,
    #[error(
        "cannot update {object}: your tip {tip} was pruned. Try fetching these namespaces: {}",
        .authors.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
    )]
    PrunedTip {
        object: crate::ObjectId,
        tip: crate::EntryId,
        authors: BTreeSet<crypto::PublicKey>,
    },
    #[error(transparent)]
    #[cfg(feature = "git2")]
    CreateChange(#[from] crate::backend::git::change::error::Create),
    #[error("failed to get references during object update: {err}")]
    Refs {
        #[source]
        err: Box<dyn std::error::Error + Send + Sync + 'static>,
    },
    #[error(transparent)]
    #[cfg(feature = "git2")]
    Git(#[from] git2::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("signer must belong to the author")]
    SignerIsNotAuthor,
}

impl Update {
    pub(crate) fn evaluate(err: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Evaluate(Box::new(err))
    }
}
