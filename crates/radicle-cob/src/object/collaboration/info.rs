// Copyright © 2022 The Radicle Link Contributors

//! [`ChangeGraphInfo`] provides a useful debugging structure for
//! representing a single [`crate::CollaborativeObject`]'s underlying
//! change graph.

use std::collections::BTreeSet;

use oid::Oid;

use crate::{ObjectId, TypeName, change_graph::ChangeGraph};

use super::error;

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
    let (_, authors) = ChangeGraph::load(storage, &refs, typename, oid);
    Ok(authors)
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
    ChangeGraph::pruned_entries(storage, refs, typename, oid)
}
