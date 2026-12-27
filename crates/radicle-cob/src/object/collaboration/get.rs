// Copyright © 2022 The Radicle Link Contributors

use crate::{
    CollaborativeObject, Evaluate, ObjectId, TypeName, change_graph::ChangeGraph, object::Objects,
};

use super::{Loaded, error};

/// Get a [`CollaborativeObject`], if it exists.
///
/// The `storage` is the backing storage for storing
/// [`crate::Entry`]s at content-addressable locations. Please see
/// [`crate::Store`] for further information.
///
/// The `typename` is the type of object to be found, while the
/// `object_id` is the identifier for the particular object under that
/// type.
pub fn get<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
) -> Result<Option<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::object::Storage,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    Ok(get_with_reachability(storage, typename, oid)?.object)
}

/// Like [`get`], also reporting authors with unreachable changes. The
/// authors are reported even if pruning left no root to evaluate.
pub fn get_with_reachability<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
) -> Result<Loaded<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::object::Storage,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    get_with_reachability_in(storage, typename, oid, &mut T::Context::default())
}

/// Like [`get_with_reachability`], sharing an evaluation context across a batch.
pub fn get_with_reachability_in<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
    context: &mut T::Context,
) -> Result<Loaded<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::object::Storage,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    let objects = storage
        .objects(typename, oid)
        .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;

    get_from_objects_with_reachability_in(storage, typename, oid, &objects, context)
}

/// Like [`get`], optionally restoring missing author refs before pruning.
/// This can write refs and walk the entire local signed history once per
/// missing namespace. Failed attempts leave normal reachability checks in place.
pub fn get_with_restore<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
    auto_restore: bool,
) -> Result<Option<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::object::Storage,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    if !auto_restore {
        return get(storage, typename, oid);
    }
    let objects = storage
        .objects(typename, oid)
        .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;

    let address = crate::Address::new(storage.repository_id(), typename, *oid);
    let restore = |author: &crypto::PublicKey| {
        storage
            .restore(author, typename, oid)
            .unwrap_or_else(|err| {
                log::warn!(target: "cob",
                    "Unable to restore {address} for {author}: {err}"
                );
                None
            })
    };
    let (graph, _) = ChangeGraph::load_with_restore(storage, &objects, typename, oid, restore);
    graph
        .map(|graph| graph.evaluate(storage).map_err(error::Retrieve::evaluate))
        .transpose()
}

/// Get a [`CollaborativeObject`] from given `objects`.
///
/// The corresponding higher-level function is [`get`], which will resolve
/// `objects` from storage.
///
/// This function is useful for callers that want to avoid re-reading
/// references from storage.
pub fn get_from_objects<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
    objects: &Objects,
) -> Result<Option<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    Ok(get_from_objects_with_reachability(storage, typename, oid, objects)?.object)
}

/// Like [`get_from_objects`], also reporting authors with unreachable changes.
/// The authors are reported even if pruning left no root to evaluate.
pub fn get_from_objects_with_reachability<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
    objects: &Objects,
) -> Result<Loaded<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    get_from_objects_with_reachability_in(
        storage,
        typename,
        oid,
        objects,
        &mut T::Context::default(),
    )
}

/// Like [`get_from_objects_with_reachability`], sharing an evaluation context across a batch.
pub fn get_from_objects_with_reachability_in<T, S>(
    storage: &S,
    typename: &TypeName,
    oid: &ObjectId,
    objects: &Objects,
    context: &mut T::Context,
) -> Result<Loaded<CollaborativeObject<T>>, error::Retrieve>
where
    T: Evaluate<S>,
    S: crate::change::Storage<
            ObjectId = crate::object::Oid,
            Parent = crate::object::Oid,
            PublicKey = crypto::PublicKey,
            Signature = crypto::Signature,
        >,
{
    let (graph, unreachable_authors) = ChangeGraph::load(storage, objects, typename, oid);
    let object = graph
        .map(|graph| {
            graph
                .evaluate_in(storage, context)
                .map_err(error::Retrieve::evaluate)
        })
        .transpose()?;
    Ok(Loaded {
        id: *oid,
        object,
        unreachable_authors,
    })
}
