// Copyright © 2022 The Radicle Link Contributors

use std::collections::BTreeMap;
use std::convert::TryFrom;
use std::path::PathBuf;
use std::sync::LazyLock;

use crypto::signature::Verifier as _;
use crypto::{PublicKey, VerifyingKey};
use did::Did;
use metadata::author::Author;
use metadata::commit::headers::Headers;
use metadata::commit::trailers::{OwnedTrailer, Trailer};
use nonempty::NonEmpty;
use oid::Oid;
use radicle_core::RepoId;

use crate::address::Resource;
use crate::change::store::VerifiedSignature;
use crate::signatures;
use crate::trailers::CommitTrailer;
use crate::{
    Embed, change,
    change::{Contents, Entry, Timestamp, store},
    signatures::ExtendedSignature,
    trailers,
};

use super::commit::{self, Commit, ParsedCommit};

/// Name of the COB manifest file.
pub const MANIFEST_BLOB_NAME: &str = "manifest";
/// Maximum number of `gpgsig` headers allowed on a single COB commit to prevent DoS.
pub const MAX_SIGNATURES: usize = 2;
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
        #[error("the 'change' found at '{0}' has an invalid signature: {1}")]
        InvalidSignature(Oid, &'static str),
        #[error("the 'change' found at '{0}' has too many signatures")]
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
        let manifest = store::Manifest::new(type_name, version).with_dual_signatures();
        let revision = write_manifest(self, &manifest, embeds, &contents)?;
        let tree = self.find_tree(revision)?;

        // Make sure there are no duplicates in the related list.
        related.sort();
        related.dedup();

        let (id, timestamp, signature) = write_commit(
            self,
            resource,
            // Commit to tips, extra parents and resource.
            tips.iter().cloned().chain(related.clone()).chain(resource),
            message,
            signer,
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
        load(self, None, id)
    }
}

/// Load a single change from Git, identifying its repository in diagnostics.
/// A standalone change does not tell us which COB it belongs to.
pub fn load(repo: &git2::Repository, rid: Option<RepoId>, id: Oid) -> Result<Entry, error::Load> {
    use crate::change::Storage as _;

    let odb = repo.odb().map_err(commit::error::Read::from)?;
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
            !matches!(repo.manifest_of(p), Err(error::Load::NoManifest(_)))
        })
        .collect();

    if resources.len() > 1 {
        return Err(error::Load::TooManyResources(id));
    }
    if log::log_enabled!(target: "cob", log::Level::Debug)
        && let Some(&resource) = resources.first()
        && !commit.parents().any(|p| p == resource)
    {
        log::debug!(target: "cob", "Resource {resource} is not a parent of change {}", Resource(rid, "commit", id));
    }

    let tree = repo.find_tree(commit.tree().into())?;
    let manifest = load_manifest(repo, &tree)?;
    let signature = verify_commit_signatures(id, &commit, &manifest)?;
    let contents = load_contents(repo, &tree, rid)?;

    Ok(Entry {
        id,
        revision: tree.id().into(),
        signature,
        resource: resources.pop(),
        related,
        parents,
        manifest,
        contents,
        timestamp,
    })
}

/// Verify exactly the signatures declared by the signed tree. Without a
/// declaration, a single signature may cover either the commit or the tree.
fn verify_commit_signatures(
    id: Oid,
    commit: &ParsedCommit<'_>,
    manifest: &store::Manifest,
) -> Result<VerifiedSignature, error::Load> {
    let invalid = |reason| error::Load::InvalidSignature(id, reason);
    if commit.values("gpgsig").count() > MAX_SIGNATURES {
        return Err(error::Load::TooManySignatures(id));
    }
    let mut headers = commit.values("gpgsig");
    let first = headers.next().ok_or(error::Load::ChangeNotSigned(id))?;
    let second = headers.next();
    if second.is_some() != manifest.requires_dual_signatures() {
        return Err(invalid("signature count does not match manifest"));
    }

    let mut canonical = String::new();
    let mut parse = |value: &str| {
        let sig = ExtendedSignature::from_pem(value.as_bytes())
            .map_err(|_| invalid("expected an SSH signature"))?;
        let pem = sig.to_pem().map_err(signatures::error::Signatures::from)?;
        canonical.push_str("\ngpgsig ");
        canonical.push_str(&pem.trim_end().replace('\n', "\n "));
        Ok::<_, error::Load>(sig)
    };
    let first = parse(first)?;
    let second = second.map(parse).transpose()?;

    let signer = first.key();
    if let Ok(did) = Did::decode(&commit.committer().email)
        && PublicKey::from(did) != *signer
    {
        return Err(invalid("signer does not match committer DID"));
    }
    let verifier =
        VerifyingKey::try_from(signer).map_err(|_| invalid("invalid signer public key"))?;
    let tree = commit.tree().as_ref();
    let verified = if let Some(second) = second {
        if second.key() != signer {
            return Err(invalid("tree and commit signers differ"));
        }
        verifier
            .verify(&commit.unsigned_bytes(), first.sig())
            .map_err(|_| invalid("expected a commit signature first"))?;
        verifier
            .verify(tree, second.sig())
            .map_err(|_| invalid("expected a tree signature second"))?;
        VerifiedSignature::dual(first, second)
    } else if verifier.verify(tree, first.sig()).is_ok() {
        return Ok(VerifiedSignature::tree(first));
    } else if verifier
        .verify(&commit.unsigned_bytes(), first.sig())
        .is_ok()
    {
        VerifiedSignature::commit(first)
    } else {
        return Err(invalid("signature does not match commit or tree payload"));
    };

    // unsigned_bytes removes entire gpgsig blocks. Require their exact
    // encoding and placement on commit-signed entries so they cannot vary
    // independently of the signed bytes. Check the original header, since
    // parsing trims values.
    let (header, _) = commit.as_str().split_once("\n\n").expect("parsed commit");
    if !header.ends_with(&canonical) {
        return Err(invalid("non-canonical signature headers"));
    }

    Ok(verified)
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

fn load_contents(
    repo: &git2::Repository,
    tree: &git2::Tree,
    rid: Option<RepoId>,
) -> Result<Contents, error::Load> {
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
                log::debug!(
                    "Ignoring entry in tree {} with invalid name: {err}",
                    Resource(rid, "tree", oid)
                );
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
    signer: &impl crypto::Signer,
    trailers: impl IntoIterator<Item = OwnedTrailer>,
    tree: git2::Tree,
) -> Result<(Oid, Timestamp, VerifiedSignature), error::Create> {
    let trailers = trailers
        .into_iter()
        .chain(resource.map(|r| trailers::CommitTrailer::Resource(r).into()));
    let author = repo.signature()?;
    #[allow(unused_variables)]
    let timestamp = author.when().seconds();

    let author = Author {
        name: String::from_utf8(author.name_bytes().to_vec())?,
        email: Did::from(signer.public_key()).encode(),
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

    let mut commit = Commit::new(
        tree.id().into(),
        parents,
        author.clone(),
        author,
        Headers::new(),
        message,
        trailers,
    );

    let commit_sig = ExtendedSignature::try_sign(signer, commit.to_string().as_bytes())
        .map_err(|source| error::Create::Signer(Box::new(source)))?;
    let tree_sig = ExtendedSignature::try_sign(signer, tree.id().as_bytes())
        .map_err(|source| error::Create::Signer(Box::new(source)))?;

    // Legacy readers keep only the last signature per key, so write
    // the tree signature last.
    for signature in [&commit_sig, &tree_sig] {
        let pem = signature
            .to_pem()
            .map_err(signatures::error::Signatures::from)?;
        commit.push_header("gpgsig", &pem);
    }
    let oid = commit::write(repo, &commit)?;

    Ok((
        oid,
        timestamp as u64,
        VerifiedSignature::dual(commit_sig, tree_sig),
    ))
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
    use crypto::signature::Verifier as _;
    use crypto::{Seed, Signer as _, SigningKey, VerifyingKey};
    use did::Did;
    use metadata::author::{Author, Time};
    use metadata::commit::headers::{Headers, Signature};
    use metadata::commit::trailers::OwnedTrailer;
    use nonempty::{NonEmpty, nonempty};
    use oid::Oid;

    use crate::change::Storage as _;
    use crate::change::store::{FeatureLevel, Manifest, Template, Version};
    use crate::change_graph::ChangeGraph;
    use crate::object;
    use crate::object::Storage as _;
    use crate::signatures::{ExtendedSignature, Signatures};
    use crate::test;
    use crate::type_name::TypeName;

    use super::{Commit, MAX_SIGNATURES, commit, error, load_contents, write_manifest};

    fn extract_ssh_signatures(commit: &Commit) -> Vec<ExtendedSignature> {
        commit
            .signatures()
            .map(|sig| match sig {
                Signature::Ssh(pem) => ExtendedSignature::from_pem(pem.as_bytes()).unwrap(),
                Signature::Pgp(_) => panic!("unexpected PGP signature"),
            })
            .collect()
    }

    fn write_custom_entry(
        repo: &git2::Repository,
        typename: &TypeName,
        parents: Vec<Oid>,
        contents: NonEmpty<Vec<u8>>,
        timestamp: i64,
        build_headers: impl FnOnce(&Commit, git2::Oid) -> Headers,
    ) -> Oid {
        write_custom_entry_with_email(
            repo,
            &Manifest::new(typename.clone(), Version::default()),
            parents,
            contents,
            timestamp,
            "tester@example.com",
            build_headers,
        )
    }

    fn write_custom_entry_with_email(
        repo: &git2::Repository,
        manifest: &Manifest,
        parents: Vec<Oid>,
        contents: NonEmpty<Vec<u8>>,
        timestamp: i64,
        email: &str,
        build_headers: impl FnOnce(&Commit, git2::Oid) -> Headers,
    ) -> Oid {
        let tree_oid = write_manifest(repo, manifest, vec![], &contents).unwrap();
        let author = Author {
            name: "Tester".to_string(),
            email: email.to_string(),
            time: Time::new(timestamp, 0),
        };
        let unsigned = Commit::new(
            tree_oid.into(),
            parents.clone(),
            author.clone(),
            author.clone(),
            Headers::new(),
            "test entry".to_string(),
            Vec::<OwnedTrailer>::new(),
        );
        let headers = build_headers(&unsigned, tree_oid);
        let commit = Commit::new(
            tree_oid.into(),
            parents,
            author.clone(),
            author,
            headers,
            "test entry".to_string(),
            Vec::<OwnedTrailer>::new(),
        );
        commit::write(repo, &commit).unwrap()
    }

    #[test]
    fn committer_and_author_email_is_signer_did() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer = SigningKey::from_seed(Seed::mock(1111));
        let typename: TypeName = "xyz.radicle.id".parse().unwrap();

        let template = Template::new(
            typename,
            Version::default(),
            vec![],
            "Initial identity".to_string(),
            vec![],
            nonempty![b"action".to_vec()],
        );

        let entry = repo.store(None, vec![], &signer, template).unwrap();
        let odb = repo.odb().unwrap();
        let object = odb.read(entry.id.into()).unwrap();
        let commit = commit::parse(object.data()).unwrap();

        assert_eq!(commit.author().name, "Terry Pratchett");
        assert_eq!(
            commit.author().email,
            Did::from(signer.public_key()).encode()
        );
        assert_eq!(commit.committer().name, commit.author().name);
        assert_eq!(
            commit.committer().email,
            Did::from(signer.public_key()).encode()
        );
        assert_eq!(commit.committer().time, commit.author().time);
    }

    #[test]
    fn write_dual_signatures() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer = SigningKey::from_seed(Seed::mock(1111));
        let verifier = VerifyingKey::try_from(signer.public_key()).unwrap();
        let typename: TypeName = "xyz.radicle.id".parse().unwrap();

        let template = Template::new(
            typename,
            Version::default(),
            vec![],
            "Initial identity".to_string(),
            vec![],
            nonempty![b"action".to_vec()],
        );

        let entry = repo.store(None, vec![], &signer, template).unwrap();
        assert_eq!(entry.feature_level(), FeatureLevel::Commit);

        let odb = repo.odb().unwrap();
        let object = odb.read(entry.id.into()).unwrap();
        let commit = commit::parse(object.data()).unwrap();
        let sigs = extract_ssh_signatures(&commit);

        let [commit_sig, tree_sig] = sigs.as_slice() else {
            panic!("store must write 2 gpgsig headers");
        };
        assert_eq!(commit_sig.key(), signer.public_key());
        assert_eq!(tree_sig.key(), signer.public_key());

        // First gpgsig covers the unsigned commit payload.
        let unsigned = commit.unsigned_bytes();
        assert!(
            verifier.verify(&unsigned, commit_sig.sig()).is_ok(),
            "first gpgsig must verify against unsigned commit bytes"
        );
        assert!(
            verifier
                .verify(entry.revision.as_ref(), commit_sig.sig())
                .is_err(),
            "first gpgsig must not verify against tree OID"
        );

        // Second gpgsig covers the tree OID.
        assert!(
            verifier
                .verify(entry.revision.as_ref(), tree_sig.sig())
                .is_ok(),
            "second gpgsig must verify against tree OID"
        );
        assert!(
            verifier.verify(&unsigned, tree_sig.sig()).is_err(),
            "second gpgsig must not verify against unsigned commit bytes"
        );

        // Legacy readers flatten via BTreeMap in Signatures::try_from, so the
        // second signature (tree) wins and passes valid_signatures().
        let flattened = Signatures::try_from(&*commit).unwrap();
        assert_eq!(flattened.len(), 1);
        assert_eq!(flattened.get(signer.public_key()), Some(tree_sig.sig()));
        let loaded = repo.load(entry.id).unwrap();
        assert!(loaded.manifest.requires_dual_signatures());
        assert_eq!(loaded.manifest, entry.manifest);
        assert_eq!(loaded.feature_level(), FeatureLevel::Commit);
        assert!(loaded.valid_signatures());
    }

    #[test]
    fn read_tree_and_commit_feature_levels() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer = SigningKey::from_seed(Seed::mock(3));
        let typename: TypeName = "xyz.radicle.id".parse().unwrap();

        let tree_entry_id = write_custom_entry(
            repo,
            &typename,
            vec![],
            nonempty![b"tree-only".to_vec()],
            100,
            |_unsigned, tree_oid| {
                let mut headers = Headers::new();
                let tree_sig = ExtendedSignature::try_sign(&signer, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );
        let tree_entry = repo.load(tree_entry_id).unwrap();
        assert_eq!(tree_entry.feature_level(), FeatureLevel::Tree);
        assert!(tree_entry.valid_signatures_for(FeatureLevel::Tree));
        assert!(!tree_entry.valid_signatures_for(FeatureLevel::Commit));

        // Two tree signatures must be rejected at load time.
        let double_tree_id = write_custom_entry(
            repo,
            &typename,
            vec![],
            nonempty![b"double-tree".to_vec()],
            100,
            |_unsigned, tree_oid| {
                let mut headers = Headers::new();
                let tree_sig = ExtendedSignature::try_sign(&signer, tree_oid.as_bytes()).unwrap();
                let pem = tree_sig.to_pem().unwrap();
                headers.push("gpgsig", pem.as_str());
                headers.push("gpgsig", pem.as_str());
                headers
            },
        );
        assert!(matches!(
            repo.load(double_tree_id),
            Err(error::Load::InvalidSignature(id, _)) if id == double_tree_id
        ));

        let commit_entry_id = write_custom_entry(
            repo,
            &typename,
            vec![],
            nonempty![b"commit-only".to_vec()],
            102,
            |unsigned, _tree_oid| {
                let mut headers = Headers::new();
                let commit_sig =
                    ExtendedSignature::try_sign(&signer, unsigned.to_string().as_bytes()).unwrap();
                headers.push("gpgsig", commit_sig.to_pem().unwrap().as_str());
                headers
            },
        );
        let commit_entry = repo.load(commit_entry_id).unwrap();
        assert_eq!(commit_entry.feature_level(), FeatureLevel::Commit);
        assert!(commit_entry.valid_signatures_for(FeatureLevel::Tree));
        assert!(commit_entry.valid_signatures_for(FeatureLevel::Commit));
    }

    #[test]
    fn signature_headers_must_match_the_signed_manifest() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer = SigningKey::from_seed(Seed::mock(3));
        let email = Did::from(signer.public_key()).encode();
        let single = Manifest::new("com.example.foo".parse().unwrap(), Version::default());
        let dual = single.clone().with_dual_signatures();
        let write = |manifest: &Manifest, scopes: &[FeatureLevel]| {
            write_custom_entry_with_email(
                repo,
                manifest,
                vec![],
                nonempty![b"entry".to_vec()],
                100,
                &email,
                |unsigned, tree| {
                    let mut headers = Headers::new();
                    let commit = unsigned.to_string();
                    for scope in scopes {
                        let bytes = match scope {
                            FeatureLevel::Tree => tree.as_bytes(),
                            FeatureLevel::Commit => commit.as_bytes(),
                        };
                        let sig = ExtendedSignature::try_sign(&signer, bytes).unwrap();
                        headers.push("gpgsig", &sig.to_pem().unwrap());
                    }
                    headers
                },
            )
        };
        use FeatureLevel::{Commit, Tree};
        for (manifest, scopes) in [
            (&single, &[Commit, Tree][..]),
            (&dual, &[Tree, Commit]),
            (&dual, &[Commit]),
            (&dual, &[Tree]),
        ] {
            let id = write(manifest, scopes);
            assert!(matches!(
                repo.load(id),
                Err(error::Load::InvalidSignature(..))
            ));
        }

        for id in [write(&single, &[Commit]), write(&dual, &[Commit, Tree])] {
            assert!(repo.load(id).unwrap().has_commit_signature());
            let odb = repo.odb().unwrap();
            let object = odb.read(id.into()).unwrap();
            let raw = std::str::from_utf8(object.data()).unwrap();
            let (header, message) = raw.split_once("\n\n").unwrap();
            let (prefix, signatures) = header.split_once("\ngpgsig ").unwrap();
            let (first, rest) = prefix.split_once('\n').unwrap();
            for changed in [
                format!("{header}\ngpgsig junk"),
                format!("{header}\ngpgsig -----BEGIN PGP SIGNATURE-----\n data"),
                format!("{header}\ngpgsig -----BEGIN SSH SIGNATURE-----\n data"),
                format!("{prefix}\ngpgsig  {signatures}"),
                format!("{first}\ngpgsig {signatures}\n{rest}"),
                format!("{prefix}\ngpgsig {}", signatures.replace('\n', "\r\n")),
                format!("{header}\n "),
            ] {
                let bytes = format!("{changed}\n\n{message}");
                let copy = odb
                    .write(git2::ObjectType::Commit, bytes.as_bytes())
                    .unwrap();
                assert!(repo.load(copy.into()).is_err());
            }
        }

        let tree_id = write(&single, &[Tree]);
        let odb = repo.odb().unwrap();
        let object = odb.read(tree_id.into()).unwrap();
        let raw = std::str::from_utf8(object.data()).unwrap();
        let (header, message) = raw.split_once("\n\n").unwrap();
        let (prefix, sig) = header.split_once("\ngpgsig ").unwrap();
        for legacy in [
            format!("{prefix}\ngpgsig {}", sig.replace('\n', "\r\n")),
            format!("{header}\n "),
        ] {
            let bytes = format!("{legacy}\n\n{message}");
            let copy = odb
                .write(git2::ObjectType::Commit, bytes.as_bytes())
                .unwrap();
            let loaded = repo.load(copy.into()).unwrap();
            assert_eq!(loaded.feature_level(), FeatureLevel::Tree);
        }
    }

    #[test]
    fn commit_signature_covers_message_whitespace() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer = SigningKey::from_seed(Seed::mock(3));
        let id = write_custom_entry(
            repo,
            &"xyz.radicle.id".parse().unwrap(),
            vec![],
            nonempty![b"entry".to_vec()],
            100,
            |_, _| Headers::new(),
        );
        let odb = repo.odb().unwrap();
        let object = odb.read(id.into()).unwrap();
        let commit = std::str::from_utf8(object.data()).unwrap();
        let (header, _) = commit.split_once("\n\n").unwrap();
        let message = " test entry  \n\n";
        let unsigned = format!("{header}\n\n{message}");
        let sig = ExtendedSignature::try_sign(&signer, unsigned.as_bytes()).unwrap();
        let pem = sig.to_pem().unwrap();
        let sig = pem.trim_end().replace('\n', "\n ");
        let write = |body: &str| {
            let raw = format!("{header}\ngpgsig {sig}\n\n{body}");
            Oid::from(
                repo.odb()
                    .unwrap()
                    .write(git2::ObjectType::Commit, raw.as_bytes())
                    .unwrap(),
            )
        };
        assert!(repo.load(write(message)).unwrap().has_commit_signature());
        assert!(matches!(
            repo.load(write(message.trim_start())),
            Err(error::Load::InvalidSignature(..))
        ));
    }

    #[test]
    fn reject_non_author_signatures_when_did_present() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer_a = SigningKey::from_seed(Seed::mock(4));
        let signer_b = SigningKey::from_seed(Seed::mock(5));
        let typename: TypeName = "xyz.radicle.id".parse().unwrap();
        let did_a = Did::from(signer_a.public_key()).encode();

        // A committer DID does not permit extra signatures.
        let multi_sig_id = write_custom_entry_with_email(
            repo,
            &Manifest::new(typename.clone(), Version::default()).with_dual_signatures(),
            vec![],
            nonempty![b"multi-sig".to_vec()],
            200,
            &did_a,
            |unsigned, tree_oid| {
                let mut headers = Headers::new();
                let commit_sig_a =
                    ExtendedSignature::try_sign(&signer_a, unsigned.to_string().as_bytes())
                        .unwrap();
                let tree_sig_a =
                    ExtendedSignature::try_sign(&signer_a, tree_oid.as_bytes()).unwrap();
                let extra_sig_b =
                    ExtendedSignature::try_sign(&signer_b, unsigned.to_string().as_bytes())
                        .unwrap();
                headers.push("gpgsig", extra_sig_b.to_pem().unwrap().as_str());
                headers.push("gpgsig", commit_sig_a.to_pem().unwrap().as_str());
                headers.push("gpgsig", tree_sig_a.to_pem().unwrap().as_str());
                headers
            },
        );
        assert!(matches!(
            repo.load(multi_sig_id),
            Err(error::Load::TooManySignatures(id)) if id == multi_sig_id
        ));
    }

    #[test]
    fn reject_excess_or_mismatched_signatures() {
        let storage = test::Storage::new();
        let repo = storage.as_raw();
        let signer_a = SigningKey::from_seed(Seed::mock(4));
        let signer_b = SigningKey::from_seed(Seed::mock(5));
        let typename: TypeName = "xyz.radicle.id".parse().unwrap();
        let did_a = Did::from(signer_a.public_key()).encode();

        // Exceed MAX_SIGNATURES.
        let too_many_id = write_custom_entry(
            repo,
            &typename,
            vec![],
            nonempty![b"dos".to_vec()],
            200,
            |_unsigned, tree_oid| {
                let mut headers = Headers::new();
                let sig = ExtendedSignature::try_sign(&signer_a, tree_oid.as_bytes()).unwrap();
                let pem = sig.to_pem().unwrap();
                for _ in 0..=MAX_SIGNATURES {
                    headers.push("gpgsig", pem.as_str());
                }
                headers
            },
        );
        assert!(matches!(
            repo.load(too_many_id),
            Err(error::Load::TooManySignatures(id)) if id == too_many_id
        ));

        // More than 2 signatures from the author's key is rejected.
        let three_author_sigs_id = write_custom_entry_with_email(
            repo,
            &Manifest::new(typename.clone(), Version::default()).with_dual_signatures(),
            vec![],
            nonempty![b"three-from-author".to_vec()],
            201,
            &did_a,
            |unsigned, tree_oid| {
                let mut headers = Headers::new();
                let commit_sig =
                    ExtendedSignature::try_sign(&signer_a, unsigned.to_string().as_bytes())
                        .unwrap();
                let tree_sig = ExtendedSignature::try_sign(&signer_a, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", commit_sig.to_pem().unwrap().as_str());
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );
        assert!(matches!(
            repo.load(three_author_sigs_id),
            Err(error::Load::TooManySignatures(id)) if id == three_author_sigs_id
        ));

        // Legacy commit (no DID in committer email) with mismatched public keys across 2 gpgsig headers.
        let mismatched_id = write_custom_entry_with_email(
            repo,
            &Manifest::new(typename.clone(), Version::default()).with_dual_signatures(),
            vec![],
            nonempty![b"mismatch".to_vec()],
            202,
            "tester@example.com",
            |unsigned, tree_oid| {
                let mut headers = Headers::new();
                let commit_sig =
                    ExtendedSignature::try_sign(&signer_a, unsigned.to_string().as_bytes())
                        .unwrap();
                let tree_sig = ExtendedSignature::try_sign(&signer_b, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", commit_sig.to_pem().unwrap().as_str());
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );
        assert!(matches!(
            repo.load(mismatched_id),
            Err(error::Load::InvalidSignature(id, _)) if id == mismatched_id
        ));

        // A DID must not turn a mismatched pair into a single signature.
        for (tree_key, commit_key) in [(&signer_a, &signer_b), (&signer_b, &signer_a)] {
            let id = write_custom_entry_with_email(
                repo,
                &Manifest::new(typename.clone(), Version::default()).with_dual_signatures(),
                vec![],
                nonempty![b"mismatch".to_vec()],
                203,
                &did_a,
                |unsigned, tree_oid| {
                    let mut headers = Headers::new();
                    let tree = ExtendedSignature::try_sign(tree_key, tree_oid.as_bytes()).unwrap();
                    let commit =
                        ExtendedSignature::try_sign(commit_key, unsigned.to_string().as_bytes())
                            .unwrap();
                    headers.push("gpgsig", &commit.to_pem().unwrap());
                    headers.push("gpgsig", &tree.to_pem().unwrap());
                    headers
                },
            );
            assert!(matches!(
                repo.load(id),
                Err(error::Load::InvalidSignature(..))
            ));
        }
    }

    #[test]
    fn history_accepts_tree_signed_entries_before_and_after_a_dual_signature() {
        let signer = SigningKey::from_seed(Seed::mock(6));
        let legacy_peer = SigningKey::from_seed(Seed::mock(7));
        let typename: TypeName = "xyz.radicle.id".parse().unwrap();
        let storage = test::Storage::new();
        let repo = storage.as_raw();

        // The signer creates the root with a legacy client.
        let root_id = write_custom_entry(
            repo,
            &typename,
            vec![],
            nonempty![b"root-v1".to_vec()],
            100,
            |_unsigned, tree_oid| {
                let mut headers = Headers::new();
                let tree_sig = ExtendedSignature::try_sign(&signer, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );

        // The same signer adds a dual-signed child.
        let did_signer = Did::from(signer.public_key()).encode();
        let dual_child_id = write_custom_entry_with_email(
            repo,
            &Manifest::new(typename.clone(), Version::default()).with_dual_signatures(),
            vec![root_id],
            nonempty![b"child-dual".to_vec()],
            200,
            &did_signer,
            |unsigned, tree_oid| {
                let mut headers = Headers::new();
                let commit_sig =
                    ExtendedSignature::try_sign(&signer, unsigned.to_string().as_bytes()).unwrap();
                let tree_sig = ExtendedSignature::try_sign(&signer, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", commit_sig.to_pem().unwrap().as_str());
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );

        // The same signer publishes another entry using a legacy client.
        let tree_child_id = write_custom_entry(
            repo,
            &typename,
            vec![dual_child_id],
            nonempty![b"child-tree-only".to_vec()],
            300,
            |_unsigned, tree_oid| {
                let mut headers = Headers::new();
                let tree_sig = ExtendedSignature::try_sign(&signer, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );

        // A second legacy client replies to the dual-signed entry.
        let legacy_peer_id = write_custom_entry(
            repo,
            &typename,
            vec![dual_child_id],
            nonempty![b"legacy-peer-v1".to_vec()],
            400,
            |_unsigned, tree_oid| {
                let mut headers = Headers::new();
                let tree_sig =
                    ExtendedSignature::try_sign(&legacy_peer, tree_oid.as_bytes()).unwrap();
                headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());
                headers
            },
        );

        let object_id = object::ObjectId::from(root_id);
        storage
            .update(signer.public_key(), &typename, &object_id, &tree_child_id)
            .unwrap();
        storage
            .update(
                legacy_peer.public_key(),
                &typename,
                &object_id,
                &legacy_peer_id,
            )
            .unwrap();

        let refs = storage.objects(&typename, &object_id).unwrap();
        let (graph, authors) = ChangeGraph::load(&storage, &refs, &typename, &object_id);
        assert!(authors.is_empty());
        let graph = graph.unwrap();
        let cob: crate::CollaborativeObject<NonEmpty<crate::Entry>> =
            graph.evaluate(&storage).unwrap();

        let applied_ids: Vec<Oid> = cob.object.iter().map(|e| e.id).collect();
        assert_eq!(
            applied_ids,
            vec![root_id, dual_child_id, tree_child_id, legacy_peer_id]
        );

        // Only the peer now publishes the dual-signed child. Its commit
        // signature suffices even though the signer's tip is the root.
        storage
            .update(signer.public_key(), &typename, &object_id, &root_id)
            .unwrap();
        let refs = storage.objects(&typename, &object_id).unwrap();
        let (graph, authors) = ChangeGraph::load(&storage, &refs, &typename, &object_id);
        assert!(authors.is_empty());
        assert_eq!(graph.unwrap().number_of_nodes(), 3);
    }

    #[test]
    fn feature_level_ordering_and_serde() {
        assert!(FeatureLevel::Tree < FeatureLevel::Commit);
        assert_eq!(FeatureLevel::default(), FeatureLevel::Tree);

        assert_eq!(
            serde_json::to_string(&FeatureLevel::Tree).unwrap(),
            "\"tree\""
        );
        assert_eq!(
            serde_json::to_string(&FeatureLevel::Commit).unwrap(),
            "\"commit\""
        );
    }

    #[test]
    fn action_indices_round_trip_in_numeric_order() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let manifest = Manifest::new("xyz.radicle.issue".parse().unwrap(), Default::default());
        let actions = NonEmpty::collect((0..300u32).map(|i| i.to_be_bytes().to_vec())).unwrap();
        let id = write_manifest(&repo, &manifest, vec![], &actions).unwrap();
        let tree = repo.find_tree(id).unwrap();
        assert_eq!(load_contents(&repo, &tree, None).unwrap(), actions);
    }

    #[test]
    fn action_indices_must_start_at_zero() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let mut builder = repo.treebuilder(None).unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        assert!(matches!(
            load_contents(&repo, &tree, None),
            Err(error::Load::NoChange(_))
        ));

        let blob = repo.blob(b"action").unwrap();
        builder
            .insert("1", blob, git2::FileMode::Blob.into())
            .unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        assert!(matches!(
            load_contents(&repo, &tree, None),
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
            let err = load_contents(&repo, &tree, None).unwrap_err();
            let error::Load::InvalidActionIndex { id, index, reason } = err else {
                panic!("unexpected error for '{name}': {err}");
            };
            assert_eq!(id, Oid::from(tree.id()));
            assert_eq!(index, name);
            assert_eq!(reason, expected);
        }
    }
}
