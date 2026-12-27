// Copyright © 2022 The Radicle Link Contributors
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt::Debug;

use did::Did;
use nonempty::NonEmpty;
use oid::Oid;

use crate::change::store::{Manifest, Version};
use crate::{Entry, History, ObjectId, TypeName, change};

pub mod error;

mod create;
pub use create::{Create, create};

mod get;
pub use get::{
    get, get_from_objects, get_from_objects_with_reachability,
    get_from_objects_with_reachability_in, get_with_reachability, get_with_reachability_in,
    get_with_restore,
};

pub mod info;

mod list;
pub use list::{list, list_with_reachability, list_with_reachability_in};

mod remove;
pub use remove::remove;

mod update;
pub use update::{Update, Updated, update};

/// The result of loading an object's change graph from a set of refs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded<T> {
    /// The identifier of the object.
    pub id: ObjectId,
    /// The retrieved value, or `None` if pruning left no root to evaluate.
    pub object: Option<T>,
    /// Authors with at least one change unreachable from their public ref
    /// for this object. Fetching their signed refs may establish reachability.
    /// Unreachable tree-signed changes and their dependents are pruned
    /// before evaluation.
    pub unreachable_authors: BTreeSet<crypto::PublicKey>,
}

impl<T> Loaded<T> {
    /// Return `None` for a missing object and an error for a pruned root.
    pub fn into_object(self) -> Result<Option<T>, error::PrunedRoot> {
        if self.object.is_none() && !self.unreachable_authors.is_empty() {
            let authors = self
                .unreachable_authors
                .into_iter()
                .map(Did::from)
                .collect();
            return Err(error::PrunedRoot::new(self.id, authors));
        }
        Ok(self.object)
    }

    /// Transform the value while preserving its reachability information.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Loaded<U> {
        Loaded {
            id: self.id,
            object: self.object.map(f),
            unreachable_authors: self.unreachable_authors,
        }
    }
}

/// A collaborative object
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollaborativeObject<T> {
    /// The manifest of this object
    pub manifest: Manifest,
    /// The materialized object resulting from traversing the history.
    pub object: T,
    /// The history DAG.
    pub history: History,
    /// The id of the object
    pub id: ObjectId,
}

impl<T> CollaborativeObject<T> {
    pub fn object(&self) -> &T {
        &self.object
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn id(&self) -> &ObjectId {
        &self.id
    }

    pub fn typename(&self) -> &TypeName {
        &self.manifest.type_name
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
}

/// An object that can be built by evaluating a history.
pub trait Evaluate<R>: Sized {
    type Error: std::error::Error + Send + Sync + 'static;

    /// State shared by the root and subsequent entries, and across objects
    /// in a batch. Use `()` for evaluations that need no shared state.
    type Context: Default;

    /// Initialize an object from its root entry with a fresh context.
    fn init(entry: &Entry, store: &R) -> Result<Self, Self::Error> {
        Self::init_in(entry, store, &mut Self::Context::default())
    }

    /// Initialize an object in the context shared by a replay or batch.
    fn init_in(entry: &Entry, store: &R, context: &mut Self::Context) -> Result<Self, Self::Error>;

    /// Apply a single history entry with a fresh context.
    fn apply<'a, I: Iterator<Item = (&'a Oid, &'a Entry)>>(
        &mut self,
        entry: &Entry,
        concurrent: I,
        store: &R,
    ) -> Result<(), Self::Error> {
        self.apply_in(entry, concurrent, store, &mut Self::Context::default())
    }

    /// Apply a history entry in the context shared by a replay or batch.
    ///
    /// During replay, `concurrent` yields the other entries still in the graph
    /// that are neither ancestors nor descendants of `entry`.
    fn apply_in<'a, I: Iterator<Item = (&'a Oid, &'a Entry)>>(
        &mut self,
        entry: &Entry,
        concurrent: I,
        store: &R,
        context: &mut Self::Context,
    ) -> Result<(), Self::Error>;
}

impl<R> Evaluate<R> for NonEmpty<Entry> {
    type Error = Infallible;
    type Context = ();

    fn init_in(
        entry: &Entry,
        _store: &R,
        _context: &mut Self::Context,
    ) -> Result<Self, Self::Error> {
        Ok(Self::new(entry.clone()))
    }

    fn apply_in<'a, I: Iterator<Item = (&'a Oid, &'a Entry)>>(
        &mut self,
        entry: &Entry,
        _concurrent: I,
        _store: &R,
        _context: &mut Self::Context,
    ) -> Result<(), Self::Error> {
        self.push(entry.clone());

        Ok(())
    }
}

/// Takes a `refname` and performs a best attempt to extract out the
/// [`TypeName`] and [`ObjectId`] from it.
///
/// This assumes that the `refname` is in a
/// [`fmt::Qualified`] format. If it has any
/// `refs/namespaces`, they will be stripped to access the underlying
/// [`fmt::Qualified`] format.
///
/// In the [`fmt::Qualified`] format it assumes that the
/// reference name is of the form:
///
///   `refs/<category>/<typename>/<object_id>[/<rest>*]`
///
/// Note that their may be more components to the path after the
/// [`ObjectId`] but they are ignored.
///
/// Also note that this will return `None` if:
///
///   * The `refname` is not [`fmt::Qualified`]
///   * The parsing of the [`ObjectId`] fails
///   * The parsing of the [`TypeName`] fails
pub fn parse_refstr<R>(name: &R) -> Option<(TypeName, ObjectId)>
where
    R: AsRef<fmt::RefStr>,
{
    use fmt::Qualified;
    let name = name.as_ref();
    let refs_cobs = match name.to_namespaced() {
        None => Qualified::from_refstr(name)?,
        Some(ns) => ns.strip_namespace_recursive(),
    };

    let (_refs, _cobs, typename, mut object_id) = refs_cobs.non_empty_components();
    let object = object_id
        .next()
        .and_then(|oid| oid.parse::<ObjectId>().ok())?;
    let name = typename.parse::<TypeName>().ok()?;
    Some((name, object))
}
