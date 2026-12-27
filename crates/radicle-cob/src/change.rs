// Copyright © 2021 The Radicle Link Contributors

use oid::Oid;

#[cfg(feature = "git2")]
pub use crate::backend::git::change::load as load_from_git;

pub mod manifest;
pub mod store;
pub use store::{Contents, EntryId, FeatureLevel, Storage, Template, Timestamp, VerifiedSignature};

/// A single change in the change graph.
pub type Entry = store::Entry<Oid, Oid, VerifiedSignature>;
