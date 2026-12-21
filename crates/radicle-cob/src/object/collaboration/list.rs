// Copyright © 2022 The Radicle Link Contributors

use crate::{CollaborativeObject, Evaluate, Loaded, TypeName};

use super::{error, get_from_objects_with_reachability};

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
        .map(|loaded| loaded.object)
        .collect())
}

/// Like [`list`], reporting unreachable authors separately for each object.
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
    let references = storage
        .types(typename)
        .map_err(|err| error::Retrieve::Refs { err: Box::new(err) })?;
    log::trace!(target: "cob", "Loaded {} references", references.len());
    let mut result = Vec::new();
    for (oid, tip_refs) in references {
        log::trace!(target: "cob", "Loading object '{oid}'");
        match get_from_objects_with_reachability(storage, typename, &oid, &tip_refs) {
            Ok(Some(obj)) => {
                log::trace!(target: "cob", "Object '{oid}' found");
                result.push(obj);
            }
            Err(e) => {
                log::trace!(target: "cob", "Object '{oid}' failed to load: {e}")
            }
            Ok(None) => {
                log::trace!(target: "cob", "Object '{oid}' not found");
            }
        }
    }
    Ok(result)
}
