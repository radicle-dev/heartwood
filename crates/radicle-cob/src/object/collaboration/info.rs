// Copyright © 2022 The Radicle Link Contributors

//! [`ChangeGraphInfo`] provides a useful debugging structure for
//! representing a single [`crate::CollaborativeObject`]'s underlying
//! change graph.

use std::collections::BTreeSet;

use oid::Oid;

pub use crate::change_graph::Entries;
use crate::{ObjectId, TypeName, change_graph::ChangeGraph};

use super::{Loaded, error};

/// Additional information about the change graph of an object
pub struct ChangeGraphInfo {
    /// The ID of the object
    pub object_id: ObjectId,
    /// The number of nodes in the change graph of the object
    pub number_of_nodes: usize,
    /// The "tips" of the change graph, i.e the object IDs pointed to by
    /// references to the object
    pub tips: BTreeSet<Oid>,
}

/// Retrieve additional information about the change graph of an object. This
/// is mostly useful for debugging and testing
///
/// The `storage` is the backing storage for storing
/// [`crate::Entry`]s at content-addressable locations. Please see
/// [`crate::Store`] for further information.
///
/// The `typename` is the type of object to be found, while the `oid`
/// is the identifier for the particular object under that type.
pub fn changegraph<S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
) -> Result<Option<ChangeGraphInfo>, error::Retrieve>
where
    S: crate::object::Storage,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    let tip_refs = storage
        .objects(typename, oid)
        .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;
    let (graph, _) = ChangeGraph::load(storage, &tip_refs, typename, oid);
    Ok(graph.map(|graph| ChangeGraphInfo {
        object_id: *oid,
        number_of_nodes: graph.number_of_nodes(),
        tips: graph.tips(),
    }))
}

/// Authors whose changes lack both a commit signature and a supporting ref.
/// Fetching their signed refs may help, even when pruning left no graph.
pub fn unreachable_authors(
    storage: &impl crate::Store,
    typename: &TypeName,
    oid: &ObjectId,
) -> Result<BTreeSet<crypto::PublicKey>, error::Retrieve> {
    let refs = storage
        .objects(typename, oid)
        .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;
    Ok(reachability(storage, typename, oid, &refs).unreachable_authors)
}

/// Check the reachability of the changes of an object from the supplied
/// refs, without evaluating it.
///
/// [`Loaded::object`] is `Some(())` if a root remains after pruning.
/// Evaluation can still fail.
///
/// Looking up the refs of one object globs over all refs in the repository.
/// Callers checking many objects can list all refs of a type once, with
/// [`crate::object::Storage::types`], and pass each object's refs here.
pub fn reachability(
    storage: &impl crate::Store,
    typename: &TypeName,
    oid: &ObjectId,
    refs: &crate::object::Objects,
) -> Loaded<()> {
    let (graph, unreachable_authors) = ChangeGraph::load(storage, refs, typename, oid);
    Loaded {
        id: *oid,
        object: graph.map(|_| ()),
        unreachable_authors,
    }
}

/// Authors whose refs in `refs` establish reachability for changes in the
/// ancestry of `tips`, including the tips themselves. Only changes without
/// a commit signature need an author ref.
///
/// Supply the refs before deletion and the tips to protect afterwards.
/// These may include unpublished drafts or newly fetched tips.
pub fn required_authors(
    storage: &impl crate::Store,
    typename: &TypeName,
    oid: &ObjectId,
    refs: &crate::object::Objects,
    tips: &[Oid],
) -> BTreeSet<crypto::PublicKey> {
    ChangeGraph::required_authors(storage, typename, oid, refs, tips)
}

/// Authors whose refs are missing from `refs` and whose changes are in the
/// ancestry of the tip that `author` published. While there are any,
/// [`crate::update`] refuses to update the object as `author` with
/// [`error::Update::PrunedTip`].
///
/// Callers can check this before an update, to avoid preparing changes
/// that cannot be saved.
pub fn blocking_authors<S>(
    storage: &S,
    refs: &crate::object::Objects,
    typename: &TypeName,
    oid: &ObjectId,
    author: &crypto::PublicKey,
) -> BTreeSet<crypto::PublicKey>
where
    S: crate::change::Storage<
            ObjectId = Oid,
            Parent = Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    ChangeGraph::load_unpruned(storage, refs, typename, oid)
        .pruned_tip(refs, typename, oid, author)
        .map(|(_, authors)| authors)
        .unwrap_or_default()
}

/// Entry IDs pruned for failing reachability on an object.
pub fn pruned_entries<S>(
    storage: &S,
    refs: &crate::object::Objects,
    typename: &TypeName,
    oid: &ObjectId,
) -> BTreeSet<Oid>
where
    S: crate::change::Storage<
            ObjectId = Oid,
            Parent = Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    Entries::load(storage, refs, typename, oid).into_pruned()
}
