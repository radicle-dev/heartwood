// Copyright © 2022 The Radicle Link Contributors

use std::{error::Error, fmt, num::NonZeroUsize};

use crypto::signature::Verifier as _;
use crypto::{ExtendedSignature, VerifyingKey};
use nonempty::NonEmpty;
use oid::Oid;
use serde::{Deserialize, Serialize};

use crate::object::collaboration::error::{Create, Update};
use crate::{TypeName, signatures};

pub use super::manifest::Manifest;

/// Type convenience for a signed change
pub type SignedEntry<P, O, K, S> = Entry<P, O, VerifiedSignature<K, S>>;

/// Verified cryptographic signature(s) on a COB change commit, encoding its
/// [`FeatureLevel`] by construction so an [`Entry`] cannot represent an
/// unverified or invalid signature state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifiedSignature<K = crypto::PublicKey, S = crypto::Signature> {
    /// Legacy single `gpgsig` header signing only the 20-byte Git tree OID.
    Tree { key: K, tree: S },
    /// Two `gpgsig` headers signing the unsigned commit bytes and the 20-byte
    /// Git tree OID, respectively.
    Dual { key: K, commit: S, tree: S },
    /// Single `gpgsig` header signing only the full unsigned commit bytes.
    Commit { key: K, commit: S },
}

impl<K, S> VerifiedSignature<K, S> {
    /// Construct a [`FeatureLevel::Tree`] verified signature.
    pub fn tree(sig: ExtendedSignature<K, S>) -> Self {
        let (key, tree) = sig.into_pair();
        Self::Tree { key, tree }
    }

    /// Construct a verified commit signature with a legacy tree signature
    /// from the same signer.
    pub fn dual(commit: ExtendedSignature<K, S>, tree: ExtendedSignature<K, S>) -> Self {
        let (key, commit) = commit.into_pair();
        let (_, tree) = tree.into_pair();
        Self::Dual { key, commit, tree }
    }

    /// Construct a [`FeatureLevel::Commit`] verified signature.
    pub fn commit(sig: ExtendedSignature<K, S>) -> Self {
        let (key, commit) = sig.into_pair();
        Self::Commit { key, commit }
    }

    /// The verified [`FeatureLevel`] of this entry.
    pub fn level(&self) -> FeatureLevel {
        match self {
            Self::Tree { .. } => FeatureLevel::Tree,
            Self::Dual { .. } | Self::Commit { .. } => FeatureLevel::Commit,
        }
    }

    /// Public key of the entry's signer.
    pub fn key(&self) -> &K {
        match self {
            Self::Tree { key, .. } | Self::Dual { key, .. } | Self::Commit { key, .. } => key,
        }
    }

    /// Verified commit-level signature, if present (`Dual` or `Commit`).
    pub fn commit_signature(&self) -> Option<&S> {
        match self {
            Self::Dual { commit, .. } | Self::Commit { commit, .. } => Some(commit),
            Self::Tree { .. } => None,
        }
    }

    /// Verified tree-level signature, if present (`Tree` or `Dual`).
    pub fn tree_signature(&self) -> Option<&S> {
        match self {
            Self::Tree { tree, .. } | Self::Dual { tree, .. } => Some(tree),
            Self::Commit { .. } => None,
        }
    }
}

/// The strongest signature verified for a COB change.
#[derive(
    Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum FeatureLevel {
    /// Only the Git tree ID is signed. The parents and other commit
    /// metadata are unsigned, so the tree can be replayed in another history.
    #[default]
    Tree,

    /// A signature covers the full unsigned commit, including its parents.
    /// The commit may also carry a tree signature for legacy clients.
    Commit,
}

impl fmt::Display for FeatureLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match &self {
            Self::Tree => "tree",
            Self::Commit => "commit",
        };
        f.write_str(s)
    }
}

/// Change entry storage.
pub trait Storage {
    type StoreError: Error + Send + Sync + 'static + Into<Create> + Into<Update>;
    type LoadError: Error + Send + Sync + 'static;

    type ObjectId;
    type Parent;

    type PublicKey;
    type Signature;

    /// The Radicle repository containing these changes, if known.
    /// A standalone Git repository need not have a Radicle identity.
    fn repository_id(&self) -> Option<radicle_core::RepoId> {
        None
    }

    /// Store a new change entry.
    #[allow(clippy::type_complexity)]
    fn store(
        &self,
        resource: Option<Self::Parent>,
        related: Vec<Self::Parent>,
        signer: &impl crypto::Signer,
        template: Template<Self::ObjectId>,
    ) -> Result<
        SignedEntry<Self::Parent, Self::ObjectId, Self::PublicKey, Self::Signature>,
        Self::StoreError,
    >;

    /// Load a change entry and verify its local signatures. Tree-only
    /// signatures additionally require a reachability check in the graph.
    #[allow(clippy::type_complexity)]
    fn load(
        &self,
        id: Self::ObjectId,
    ) -> Result<
        SignedEntry<Self::Parent, Self::ObjectId, Self::PublicKey, Self::Signature>,
        Self::LoadError,
    >;

    /// Returns the parents of the object with the specified ID.
    fn parents_of(&self, id: &Oid) -> Result<Vec<Oid>, Self::LoadError>;

    /// Load only the manifest of the change entry.
    fn manifest_of(&self, id: &Oid) -> Result<Manifest, Self::LoadError>;
}

/// Change template, used to create a new change.
pub struct Template<Id> {
    pub version: Version,
    pub type_name: TypeName,
    pub tips: Vec<Id>,
    pub message: String,
    pub embeds: Vec<Embed<Oid>>,
    pub contents: NonEmpty<Vec<u8>>,
}

impl<Id> Template<Id> {
    #[must_use]
    pub fn new(
        type_name: TypeName,
        version: Version,
        tips: Vec<Id>,
        message: String,
        embeds: Vec<Embed<Oid>>,
        contents: NonEmpty<Vec<u8>>,
    ) -> Self {
        Self {
            type_name,
            version,
            tips,
            message,
            embeds,
            contents,
        }
    }
}

/// Entry contents.
/// This is the change payload.
pub type Contents = NonEmpty<Vec<u8>>;

/// Local time in seconds since epoch.
pub type Timestamp = u64;

/// A unique identifier for a history entry.
pub type EntryId = Oid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<Resource, Id, Signature> {
    /// The content address of the entry itself.
    pub id: Id,
    /// The content address of the tree of the entry.
    pub revision: Id,
    /// The cryptographic signature(s) and their public keys of the
    /// authors.
    pub signature: Signature,
    /// The parent resource that this change lives under. For example,
    /// this change could be for a patch of a project.
    pub resource: Option<Resource>,
    /// Parent changes.
    pub parents: Vec<Resource>,
    /// Other parents this change depends on.
    pub related: Vec<Resource>,
    /// The manifest describing the type of object as well as the type
    /// of history for this entry.
    pub manifest: Manifest,
    /// The contents that describe entry.
    pub contents: Contents,
    /// Timestamp of change.
    pub timestamp: Timestamp,
}

impl<Resource, Id, S> fmt::Display for Entry<Resource, Id, S>
where
    Id: fmt::Display,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Entry {{ id: {} }}", self.id)
    }
}

impl<Resource, Id, Signatures> Entry<Resource, Id, Signatures> {
    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn type_name(&self) -> &TypeName {
        &self.manifest.type_name
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    pub fn resource(&self) -> Option<&Resource> {
        self.resource.as_ref()
    }
}

impl<R, Id> Entry<R, Id, signatures::Signatures>
where
    Id: AsRef<[u8]>,
{
    pub fn valid_signatures(&self) -> bool {
        self.signature.iter().all(|(key, sig)| {
            VerifyingKey::try_from(key)
                .and_then(|verifier| verifier.verify(self.revision.as_ref(), sig))
                .is_ok()
        })
    }
}

impl<R, Id, K, S> Entry<R, Id, VerifiedSignature<K, S>> {
    /// Returns the verified signature [`FeatureLevel`] of this entry.
    pub fn feature_level(&self) -> FeatureLevel {
        self.signature.level()
    }

    /// Returns `true` if this entry has a verified signature over the full
    /// unsigned commit bytes.
    pub fn has_commit_signature(&self) -> bool {
        self.signature.commit_signature().is_some()
    }

    /// Returns `true` if this entry has a verified signature over the 20-byte
    /// Git tree OID.
    pub fn has_tree_signature(&self) -> bool {
        self.signature.tree_signature().is_some()
    }

    pub fn valid_signatures(&self) -> bool {
        self.valid_signatures_for(FeatureLevel::default())
    }

    /// Check whether this entry's verified [`FeatureLevel`] is at least `required`.
    pub fn valid_signatures_for(&self, required: FeatureLevel) -> bool {
        self.feature_level() >= required
    }

    pub fn author(&self) -> &K {
        self.signature.key()
    }
}

/// COB version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Version(NonZeroUsize);

impl Default for Version {
    fn default() -> Self {
        Version(NonZeroUsize::MIN)
    }
}

impl From<Version> for usize {
    fn from(value: Version) -> Self {
        value.0.into()
    }
}

impl From<NonZeroUsize> for Version {
    fn from(value: NonZeroUsize) -> Self {
        Self(value)
    }
}

impl Version {
    pub fn new(version: usize) -> Option<Self> {
        NonZeroUsize::new(version).map(Self)
    }
}

/// Embedded object.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Embed<T = Vec<u8>> {
    /// File name.
    pub name: String,
    /// File content or content hash.
    pub content: T,
}

#[cfg(feature = "git2")]
impl<T: From<Oid>> Embed<T> {
    /// Create a new embed.
    pub fn store(
        name: impl ToString,
        content: &[u8],
        repo: &git2::Repository,
    ) -> Result<Self, git2::Error> {
        let oid = repo.blob(content)?;

        Ok(Self {
            name: name.to_string(),
            content: T::from(oid.into()),
        })
    }
}

#[cfg(feature = "git2")]
impl Embed<Vec<u8>> {
    /// Get the object id of the embedded content.
    #[must_use]
    pub fn oid(&self, format: oid::ObjectFormat) -> Oid {
        // SAFETY: This should not fail since we are using a valid object type.
        git2::Oid::hash_object_ext(git2::ObjectType::Blob, &self.content, format.into())
            .expect("Embed::oid: invalid object")
            .into()
    }

    /// Return an embed where the content is replaced by a content hash.
    #[must_use]
    pub fn hashed<T: From<Oid>>(&self, format: oid::ObjectFormat) -> Embed<T> {
        Embed {
            name: self.name.clone(),
            content: T::from(self.oid(format)),
        }
    }
}

impl Embed<Oid> {
    /// Get the object id of the embedded content.
    #[must_use]
    pub fn oid(&self) -> Oid {
        self.content
    }
}
