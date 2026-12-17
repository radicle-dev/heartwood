// Copyright © 2022 The Radicle Link Contributors

use std::collections::BTreeMap;
use std::convert::TryFrom;
use std::path::PathBuf;
use std::sync::LazyLock;

use metadata::author::Author;
use metadata::commit::headers::Headers;
use metadata::commit::trailers::{OwnedTrailer, Trailer};
use nonempty::NonEmpty;
use oid::Oid;

use crate::signatures;
use crate::trailers::CommitTrailer;
use crate::{
    Embed, change,
    change::{Contents, Entry, Timestamp, store},
    signatures::{ExtendedSignature, Signatures},
    trailers,
};

use super::commit::{self, Commit};

/// Name of the COB manifest file.
pub const MANIFEST_BLOB_NAME: &str = "manifest";
/// Path under which COB embeds are kept.
pub static EMBEDS_PATH: LazyLock<PathBuf> = LazyLock::new(|| PathBuf::from("embeds"));

pub mod error {
    use std::str::Utf8Error;
    use std::string::FromUtf8Error;

    use oid::Oid;
    use thiserror::Error;

    use crate::signatures::error::Signatures;

    #[derive(Debug, Error)]
    pub enum Create {
        #[error(transparent)]
        WriteCommit(#[from] super::super::commit::error::Write),
        #[error(transparent)]
        FromUtf8(#[from] FromUtf8Error),
        #[error(transparent)]
        Git(#[from] git2::Error),
        #[error(transparent)]
        Signer(#[from] Box<dyn std::error::Error + Send + Sync + 'static>),
        #[error(transparent)]
        Signatures(#[from] Signatures),
        #[error(transparent)]
        Utf8(#[from] Utf8Error),
    }

    #[derive(Debug, Error, PartialEq, Eq)]
    pub enum ActionIndex {
        #[error("signs are not allowed")]
        Signed,
        #[error("leading zeros are not allowed")]
        LeadingZero,
        #[error("index could not be parsed: {0}")]
        ParseInt(#[from] std::num::ParseIntError),
        #[error("duplicate index")]
        Duplicate,
        #[error("expected index '{expected}'")]
        Gap { expected: usize },
    }

    #[derive(Debug, Error)]
    pub enum Load {
        #[error(transparent)]
        Read(#[from] super::super::commit::error::Read),
        #[error(transparent)]
        Signatures(#[from] Signatures),
        #[error(transparent)]
        Git(#[from] git2::Error),
        #[error("a 'manifest' file was expected be found in '{0}'")]
        NoManifest(Oid),
        #[error("the 'manifest' found at '{0}' was not a blob")]
        ManifestIsNotBlob(Oid),
        #[error("the 'manifest' found at '{id}' was invalid: {err}")]
        InvalidManifest {
            id: Oid,
            #[source]
            err: serde_json::Error,
        },
        #[error("a 'change' file was expected be found in '{0}'")]
        NoChange(Oid),
        #[error("invalid action index '{index}' in tree '{id}': {reason}")]
        InvalidActionIndex {
            id: Oid,
            index: String,
            #[source]
            reason: ActionIndex,
        },
        #[error("the 'change' found at '{0}' was not a blob")]
        ChangeNotBlob(Oid),
        #[error("the 'change' found at '{0}' was not signed")]
        ChangeNotSigned(Oid),
        #[error("the 'change' found at '{0}' has more than one signature")]
        TooManySignatures(Oid),
        #[error("the 'change' found at '{0}' has more than one resource trailer")]
        TooManyResources(Oid),
        #[error(transparent)]
        ResourceTrailer(#[from] super::trailers::error::InvalidResourceTrailer),
        #[error("non utf-8 characters in commit message")]
        Utf8(#[from] FromUtf8Error),
    }
}

impl change::Storage for git2::Repository {
    type StoreError = error::Create;
    type LoadError = error::Load;

    type ObjectId = Oid;
    type Parent = Oid;

    type PublicKey = crypto::PublicKey;
    type Signature = crypto::Signature;

    fn store(
        &self,
        resource: Option<Self::Parent>,
        mut related: Vec<Self::Parent>,
        signer: &impl crypto::Signer,
        spec: store::Template<Self::ObjectId>,
    ) -> Result<Entry, Self::StoreError> {
        let change::Template {
            version,
            type_name,
            tips,
            message,
            embeds,
            contents,
        } = spec;
        let manifest = store::Manifest::new(type_name, version);
        let revision = write_manifest(self, &manifest, embeds, &contents)?;
        let tree = self.find_tree(revision)?;
        let signature = ExtendedSignature::try_sign(signer, revision.as_bytes())
            .map_err(|source| error::Create::Signer(Box::new(source)))?;

        // Make sure there are no duplicates in the related list.
        related.sort();
        related.dedup();

        let (id, timestamp) = write_commit(
            self,
            resource,
            // Commit to tips, extra parents and resource.
            tips.iter().cloned().chain(related.clone()).chain(resource),
            message,
            signature.clone(),
            related
                .iter()
                .map(|p| trailers::CommitTrailer::Related(*p).into()),
            tree,
        )?;

        Ok(Entry {
            id,
            revision: revision.into(),
            signature,
            resource,
            parents: tips,
            related,
            manifest,
            contents,
            timestamp,
        })
    }

    fn parents_of(&self, id: &Oid) -> Result<Vec<Oid>, Self::LoadError> {
        Ok(self
            .find_commit(id.into())?
            .parent_ids()
            .map(Oid::from)
            .collect::<Vec<_>>())
    }

    fn manifest_of(&self, id: &Oid) -> Result<crate::Manifest, Self::LoadError> {
        let commit = self.find_commit(id.into())?;
        let tree = commit.tree()?;
        load_manifest(self, &tree)
    }

    fn load(&self, id: Self::ObjectId) -> Result<Entry, Self::LoadError> {
        let odb = self.odb().map_err(commit::error::Read::from)?;
        let object = odb.read(id.into()).map_err(commit::error::Read::from)?;
        let commit = commit::parse(object.data())?;
        let timestamp = commit.committer().time.seconds() as u64;
        let trailers = parse_trailers(commit.trailers())?;
        let (resources, related): (Vec<_>, Vec<_>) = trailers.iter().partition(|t| match t {
            CommitTrailer::Resource(_) => true,
            CommitTrailer::Related(_) => false,
        });
        let mut resources = resources.into_iter().map(|r| r.oid()).collect::<Vec<_>>();
        let related = related.into_iter().map(|r| r.oid()).collect::<Vec<_>>();
        let parents = commit
            .parents()
            .filter(|p| !resources.contains(p) && !related.contains(p))
            .filter(|p| {
                // Before `a46bcb22`, operations on `xyz.radicle.patch` had parents
                // that were not COB operations but commits in the underlying
                // repository, i.e. "code commits".
                !matches!(self.manifest_of(p), Err(error::Load::NoManifest(_)))
            })
            .collect();
        let mut signatures = Signatures::try_from(&*commit)?
            .into_iter()
            .collect::<Vec<_>>();
        let Some((key, sig)) = signatures.pop() else {
            return Err(error::Load::ChangeNotSigned(id));
        };
        if !signatures.is_empty() {
            return Err(error::Load::TooManySignatures(id));
        }
        if resources.len() > 1 {
            return Err(error::Load::TooManyResources(id));
        }
        if log::log_enabled!(target: "cob", log::Level::Debug)
            && let Some(&resource) = resources.first()
            && !commit.parents().any(|p| p == resource)
        {
            log::debug!(target: "cob", "Resource {resource} is not a parent of change {id}");
        }

        let tree = self.find_tree(commit.tree().into())?;
        let manifest = load_manifest(self, &tree)?;
        let contents = load_contents(self, &tree)?;

        Ok(Entry {
            id,
            revision: tree.id().into(),
            signature: ExtendedSignature::new(key, sig),
            resource: resources.pop(),
            related,
            parents,
            manifest,
            contents,
            timestamp,
        })
    }
}

fn parse_trailers<'a>(
    trailers: impl Iterator<Item = Trailer<'a>>,
) -> Result<Vec<trailers::CommitTrailer>, error::Load> {
    let mut parsed = Vec::new();
    for trailer in trailers {
        match trailers::CommitTrailer::try_from(trailer) {
            Err(trailers::error::InvalidResourceTrailer::WrongToken) => {
                continue;
            }
            Err(err) => return Err(err.into()),
            Ok(t) => parsed.push(t),
        }
    }
    Ok(parsed)
}

fn load_manifest(
    repo: &git2::Repository,
    tree: &git2::Tree,
) -> Result<store::Manifest, error::Load> {
    let manifest_tree_entry = tree
        .get_name(MANIFEST_BLOB_NAME)
        .ok_or_else(|| error::Load::NoManifest(tree.id().into()))?;
    let manifest_object = manifest_tree_entry.to_object(repo)?;
    let manifest_blob = manifest_object
        .as_blob()
        .ok_or_else(|| error::Load::ManifestIsNotBlob(tree.id().into()))?;

    serde_json::from_slice(manifest_blob.content()).map_err(|err| error::Load::InvalidManifest {
        id: tree.id().into(),
        err,
    })
}

fn load_contents(repo: &git2::Repository, tree: &git2::Tree) -> Result<Contents, error::Load> {
    use error::ActionIndex;

    let oid = tree.id().into();
    let mut ops = BTreeMap::new();
    let invalid = |index, reason| error::Load::InvalidActionIndex {
        id: oid,
        index,
        reason,
    };

    for entry in tree.iter() {
        let name = match entry.name() {
            Ok(name) => name,
            Err(err) => {
                log::debug!("Ignoring entry in tree '{oid}' with invalid name: {err}");
                continue;
            }
        };

        let digits = name.strip_prefix(['+', '-']).unwrap_or(name);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            if digits != name {
                return Err(invalid(name.to_owned(), ActionIndex::Signed));
            }
            if name.len() > 1 && name.starts_with('0') {
                return Err(invalid(name.to_owned(), ActionIndex::LeadingZero));
            }
            let index = name
                .parse::<usize>()
                .map_err(|err| invalid(name.to_owned(), err.into()))?;

            if entry.kind() != Some(git2::ObjectType::Blob) {
                return Err(error::Load::ChangeNotBlob(entry.id().into()));
            }
            let blob = repo.find_blob(entry.id())?;
            if ops.insert(index, blob.content().to_vec()).is_some() {
                return Err(invalid(name.to_owned(), ActionIndex::Duplicate));
            }
        }
    }

    if let (Some((&min, _)), Some((&max, _))) = (ops.first_key_value(), ops.last_key_value())
        && (min != 0 || max != ops.len() - 1)
    {
        for (expected, &index) in ops.keys().enumerate() {
            if index != expected {
                return Err(invalid(index.to_string(), ActionIndex::Gap { expected }));
            }
        }
    }

    NonEmpty::collect(ops.into_values()).ok_or(error::Load::NoChange(oid))
}

fn write_commit(
    repo: &git2::Repository,
    resource: Option<oid::Oid>,
    parents: impl IntoIterator<Item = oid::Oid>,
    message: String,
    signature: ExtendedSignature,
    trailers: impl IntoIterator<Item = OwnedTrailer>,
    tree: git2::Tree,
) -> Result<(Oid, Timestamp), error::Create> {
    let trailers: Vec<OwnedTrailer> = trailers
        .into_iter()
        .chain(resource.map(|r| trailers::CommitTrailer::Resource(r).into()))
        .collect();
    let author = repo.signature()?;
    #[allow(unused_variables)]
    let timestamp = author.when().seconds();

    let mut headers = Headers::new();
    headers.push(
        "gpgsig",
        signature
            .to_pem()
            .map_err(signatures::error::Signatures::from)?
            .as_str(),
    );

    let author = Author {
        name: String::from_utf8(author.name_bytes().to_vec())?,
        email: String::from_utf8(author.email_bytes().to_vec())?,
        time: {
            let when = author.when();
            metadata::author::Time::new(when.seconds(), when.offset_minutes())
        },
    };

    #[cfg(feature = "stable-commit-ids")]
    // Ensures the commit id doesn't change on every run.
    let (author, timestamp) = {
        let stable = crate::stable::read_timestamp();
        (
            Author {
                time: metadata::author::Time::new(stable, 0),
                ..author
            },
            stable,
        )
    };
    let (author, timestamp) = if let Ok(s) = std::env::var(super::GIT_COMMITTER_DATE) {
        let Ok(timestamp) = s.trim().parse::<i64>() else {
            panic!(
                "Invalid timestamp value {s:?} for `{}`",
                super::GIT_COMMITTER_DATE
            );
        };
        let author = Author {
            time: metadata::author::Time::new(timestamp, 0),
            ..author
        };
        (author, timestamp)
    } else {
        (author, timestamp)
    };

    let commit = Commit::new(
        tree.id().into(),
        parents,
        author.clone(),
        author,
        headers,
        message,
        trailers,
    );
    let oid = commit::write(repo, &commit)?;

    Ok((oid, timestamp as u64))
}

fn write_manifest(
    repo: &git2::Repository,
    manifest: &store::Manifest,
    embeds: Vec<Embed<Oid>>,
    contents: &NonEmpty<Vec<u8>>,
) -> Result<git2::Oid, git2::Error> {
    let mut root = repo.treebuilder(None)?;

    // Insert manifest file into tree.
    {
        // SAFETY: we're serializing to an in memory buffer so the only source of
        // errors here is a programming error, which we can't recover from.
        #[allow(clippy::unwrap_used)]
        let manifest = serde_json::to_vec(manifest).unwrap();
        let manifest_oid = repo.blob(&manifest)?;

        root.insert(
            MANIFEST_BLOB_NAME,
            manifest_oid,
            git2::FileMode::Blob.into(),
        )?;
    }

    // Insert each COB entry.
    for (ix, op) in contents.iter().enumerate() {
        let oid = repo.blob(op.as_ref())?;
        root.insert(ix.to_string(), oid, git2::FileMode::Blob.into())?;
    }

    // Insert each embed in a tree at `/embeds`.
    if !embeds.is_empty() {
        let mut embeds_tree = repo.treebuilder(None)?;

        for embed in embeds {
            let oid = embed.content;
            let path = PathBuf::from(embed.name);

            embeds_tree.insert(path, oid.into(), git2::FileMode::Blob.into())?;
        }
        let oid = embeds_tree.write()?;

        root.insert(&*EMBEDS_PATH, oid, git2::FileMode::Tree.into())?;
    }
    let oid = root.write()?;

    Ok(oid)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn action_indices_round_trip_in_numeric_order() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let manifest =
            store::Manifest::new("xyz.radicle.issue".parse().unwrap(), Default::default());
        let actions = NonEmpty::collect((0..300u32).map(|i| i.to_be_bytes().to_vec())).unwrap();
        let id = write_manifest(&repo, &manifest, vec![], &actions).unwrap();
        let tree = repo.find_tree(id).unwrap();
        assert_eq!(load_contents(&repo, &tree).unwrap(), actions);
    }

    #[test]
    fn action_indices_must_start_at_zero() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let mut builder = repo.treebuilder(None).unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        assert!(matches!(
            load_contents(&repo, &tree),
            Err(error::Load::NoChange(_))
        ));

        let blob = repo.blob(b"action").unwrap();
        builder
            .insert("1", blob, git2::FileMode::Blob.into())
            .unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        assert!(matches!(
            load_contents(&repo, &tree),
            Err(error::Load::InvalidActionIndex {
                reason: error::ActionIndex::Gap { expected: 0 },
                ..
            })
        ));
    }

    #[test]
    fn reject_ambiguous_or_missing_action_indices() {
        use error::ActionIndex;

        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let blob = repo.blob(b"action").unwrap();
        for (name, expected) in [
            ("-1", ActionIndex::Signed),
            ("+1", ActionIndex::Signed),
            ("01", ActionIndex::LeadingZero),
            ("00", ActionIndex::LeadingZero),
            ("2", ActionIndex::Gap { expected: 1 }),
        ] {
            let mut builder = repo.treebuilder(None).unwrap();
            builder
                .insert("0", blob, git2::FileMode::Blob.into())
                .unwrap();
            builder
                .insert(name, blob, git2::FileMode::Blob.into())
                .unwrap();
            let tree = repo.find_tree(builder.write().unwrap()).unwrap();
            let err = load_contents(&repo, &tree).unwrap_err();
            let error::Load::InvalidActionIndex { id, index, reason } = err else {
                panic!("unexpected error for '{name}': {err}");
            };
            assert_eq!(id, Oid::from(tree.id()));
            assert_eq!(index, name);
            assert_eq!(reason, expected);
        }
    }
}
