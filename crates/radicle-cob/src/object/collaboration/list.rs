// Copyright © 2022 The Radicle Link Contributors

use crate::{CollaborativeObject, Evaluate, Loaded, TypeName};

use super::{error, get_from_objects_with_reachability_in};

/// List a set of [`CollaborativeObject`].
///
/// The `storage` is the backing storage for storing
/// [`crate::Entry`]s at content-addressable locations. Please see
/// [`crate::Store`] for further information.
///
/// The `typename` is the type of objects to be listed.
pub fn list<T, S>(
    storage: &S,
    typename: &TypeName,
) -> Result<Vec<CollaborativeObject<T>>, error::Retrieve>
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
    Ok(list_with_reachability(storage, typename)?
        .into_iter()
        .filter_map(|loaded| loaded.object)
        .collect())
}

/// Like [`list`], reporting unreachable authors separately for each object.
/// Objects whose root was pruned are listed without a value, so that callers
/// can tell whom to fetch for objects that can no longer be evaluated.
pub fn list_with_reachability<T, S>(
    storage: &S,
    typename: &TypeName,
) -> Result<Vec<Loaded<CollaborativeObject<T>>>, error::Retrieve>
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
    list_with_reachability_in(storage, typename, &mut T::Context::default())
}

/// Like [`list_with_reachability`], sharing an evaluation context across a batch.
pub fn list_with_reachability_in<T, S>(
    storage: &S,
    typename: &TypeName,
    context: &mut T::Context,
) -> Result<Vec<Loaded<CollaborativeObject<T>>>, error::Retrieve>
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
    let references = storage
        .types(typename)
        .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;
    let rid = storage.repository_id();
    let collection = crate::Address::collection(rid, typename);
    log::trace!(target: "cob", "{collection}: Loaded {} references", references.len());
    let mut result = Vec::new();
    for (oid, tip_refs) in references {
        let address = crate::Address::new(rid, typename, oid);
        log::trace!(target: "cob", "Loading {address}");
        match get_from_objects_with_reachability_in(storage, typename, &oid, &tip_refs, context) {
            Ok(loaded) if loaded.object.is_some() || !loaded.unreachable_authors.is_empty() => {
                log::trace!(target: "cob", "{address} found");
                result.push(loaded);
            }
            Ok(_) => {
                log::trace!(target: "cob", "{address} not found");
            }
            Err(e) => {
                log::trace!(target: "cob", "{address} failed to load: {e}")
            }
        }
    }
    Ok(result)
}
