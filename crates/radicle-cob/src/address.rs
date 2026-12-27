use std::fmt;

use radicle_core::RepoId;

use crate::{ObjectId, TypeName};

/// The address of a collaborative object. Displays as a RIP-4 URI when
/// the repository is known, or as the local type and object ID otherwise.
#[derive(Clone, Copy, Debug)]
pub struct Address<'a> {
    pub repository: Option<RepoId>,
    pub type_name: &'a TypeName,
    pub id: ObjectId,
}

impl<'a> Address<'a> {
    #[must_use]
    pub fn new(
        repository: impl Into<Option<RepoId>>,
        type_name: &'a TypeName,
        id: impl Into<ObjectId>,
    ) -> Self {
        Self {
            repository: repository.into(),
            type_name,
            id: id.into(),
        }
    }

    /// Address all objects of a given type in a repository.
    #[must_use]
    pub fn collection(repository: Option<RepoId>, type_name: &TypeName) -> impl fmt::Display {
        Resource(repository, "cob", type_name)
    }
}

impl fmt::Display for Address<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}",
            Self::collection(self.repository, self.type_name),
            self.id
        )
    }
}

/// A repository-relative RIP-4 resource, e.g. a COB type or a Git commit.
pub(crate) struct Resource<T>(pub Option<RepoId>, pub &'static str, pub T);

impl<T: fmt::Display> fmt::Display for Resource<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(repository, kind, id) = self;
        if let Some(rid) = repository {
            write!(f, "{rid}/{kind}/")?;
        }
        write!(f, "{id}")
    }
}
