use std::path::Path;
use std::str::FromStr;

use crate::cob::{Embed, Title, Uri};
use crate::crypto::PublicKey;
use crate::git;
use crate::identity::doc::{PayloadId, Visibility};
use crate::identity::{Action, Doc, IdentityMut, RepoId};
use crate::node::Alias;
use crate::rad;
use crate::storage::ReadRepository as _;
use crate::storage::git::transport;
use crate::storage::git::{Repository, Storage};
use crate::storage::refs::SignedRefs;

/// The birth of the Radicle project, January 1st, 2018.
pub const RADICLE_EPOCH: i64 = 1514817556;

const USER_NAME: &str = "anonymous";
const USER_EMAIL: &str = "anonymous@radicle.example.com";

/// Create a new user info object.
#[must_use]
pub fn user() -> git::UserInfo {
    git::UserInfo {
        alias: Alias::new("Radcliff"),
        key: PublicKey::from_str("z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi").unwrap(),
    }
}

/// Create a new storage with a project.
pub fn storage(
    path: impl AsRef<Path>,
    signer: &impl crypto::Signer,
) -> Result<Storage, rad::InitError> {
    let path = path.as_ref();

    let key = signer.public_key();

    let storage = Storage::open(
        path.join("storage"),
        git::UserInfo {
            alias: Alias::new("Radcliff"),
            key: *key,
        },
    )?;

    transport::local::register(storage.clone());
    transport::remote::mock::register(key, storage.path());

    for (name, desc) in [
        ("acme", "Acme's repository"),
        ("vim", "A text editor"),
        ("rx", "A pixel editor"),
    ] {
        let (repo, _) = repository(path.join("workdir").join(name));
        rad::init(
            &repo,
            name.try_into().unwrap(),
            desc,
            git::fmt::refname!("master"),
            Visibility::default(),
            signer,
            &storage,
        )?;
    }

    Ok(storage)
}

/// Create a new repository at the given path, and initialize it into a project.
pub fn project(
    path: impl AsRef<Path>,
    storage: &Storage,
    signer: &impl crypto::Signer,
) -> Result<(RepoId, SignedRefs, git::raw::Repository, git::raw::Oid), rad::InitError> {
    transport::local::register(storage.clone());

    let (working, head) = repository(path);
    let (id, _, refs) = rad::init(
        &working,
        "acme".try_into().unwrap(),
        "Acme's repository",
        git::fmt::refname!("master"),
        Visibility::default(),
        signer,
        storage,
    )?;

    Ok((id, refs, working, head))
}

/// Propose the given document with an invalid project name, as a client
/// that does not validate payloads would.
pub fn propose_invalid_project_name<S: crypto::Signer>(
    identity: &mut IdentityMut<'_, '_, Repository, S>,
    signer: &S,
    doc: &Doc,
) -> git::Oid {
    let parent = Some(identity.current);
    let doc = doc
        .clone()
        .with_edits(|raw| {
            raw.payload
                .get_mut(PayloadId::project())
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("name".into(), "Radicle Ansible Playbook".into());
        })
        .unwrap();

    identity
        .transaction("Propose revision", |tx, repo| {
            let (blob, bytes) = doc.encode(repo.object_format()).unwrap();
            tx.embed([Embed::<Uri>::store("radicle.json", &bytes, &repo.backend).unwrap()])?;
            tx.push(Action::Revision {
                title: Title::new("Use an invalid name").unwrap(),
                description: String::new(),
                blob,
                parent,
                signature: signer.sign(blob.as_ref()),
            })
        })
        .unwrap()
}

/// Creates a regular repository at the given path with a couple of commits.
pub fn repository<P: AsRef<Path>>(path: P) -> (git::raw::Repository, git::raw::Oid) {
    let (repo, oid) = repository_with(
        path,
        git::raw::RepositoryInitOptions::new().external_template(false),
    );
    repo.checkout_head(None).unwrap();
    (repo, oid)
}

pub fn bare_repository<P: AsRef<Path>>(path: P) -> (git::raw::Repository, git::raw::Oid) {
    repository_with(
        path,
        git::raw::RepositoryInitOptions::new()
            .external_template(false)
            .bare(true),
    )
}

fn repository_with<P: AsRef<Path>>(
    path: P,
    opts: &mut git::raw::RepositoryInitOptions,
) -> (git::raw::Repository, git::raw::Oid) {
    let repo = git::raw::Repository::init_opts(path, opts).unwrap();

    {
        let mut config = repo.config().unwrap();
        config.set_str("user.name", USER_NAME).unwrap();
        config.set_str("user.email", USER_EMAIL).unwrap();
        config.set_bool("core.autocrlf", false).unwrap();

        // In Git 2.48.0, the option `remote.<name>.followRemoteHEAD` was added.
        // Git versions older than 2.48.0 behave as if this option is set to
        // `never`.
        // We set it explicitly here for testing purposes, for consistent output
        // of commands like `git branch -r` and `git show-ref`.
        // Once Radicle requires Git 2.48.0 or newer, we can remove this
        // (and adjust our tests to the new default behavior, creating `HEAD`).
        config
            .set_str("remote.rad.followRemoteHEAD", "never")
            .unwrap();
    }

    let sig = git::raw::Signature::new(
        USER_NAME,
        USER_EMAIL,
        &git::raw::Time::new(RADICLE_EPOCH, 0),
    )
    .unwrap();

    let head = git::initial_commit(&repo, &sig).unwrap();
    let tree = git::write_tree(Path::new("README"), "Hello World!\n".as_bytes(), &repo).unwrap();
    let oid = {
        let commit = git::commit(
            &repo,
            &head,
            git::fmt::refname!("refs/heads/master").as_refstr(),
            "Second commit",
            &sig,
            &tree,
        )
        .unwrap();

        commit.id()
    };
    repo.set_head("refs/heads/master").unwrap();

    drop(tree);
    drop(head);

    (repo, oid)
}

/// Create an empty commit on the current branch.
#[must_use]
pub fn commit(msg: &str, parents: &[git::raw::Oid], repo: &git::raw::Repository) -> git::Oid {
    let head = repo.head().unwrap();
    let sig = git::raw::Signature::new(
        USER_NAME,
        USER_EMAIL,
        &git::raw::Time::new(RADICLE_EPOCH, 0),
    )
    .unwrap();
    let tree = head.peel_to_commit().unwrap().tree().unwrap();
    let parents = parents
        .iter()
        .map(|p| repo.find_commit(*p).unwrap())
        .collect::<Vec<_>>();
    let parents = parents.iter().collect::<Vec<_>>(); // Get references.

    repo.commit(None, &sig, &sig, msg, &tree, &parents)
        .unwrap()
        .into()
}

/// Create an (annotated) tag of the given commit.
#[must_use]
pub fn tag(
    name: &str,
    message: &str,
    commit: git::raw::Oid,
    repo: &git::raw::Repository,
) -> git::Oid {
    let target = repo
        .find_object(commit, Some(git::raw::ObjectType::Commit))
        .unwrap();
    let tagger = git::raw::Signature::new(
        USER_NAME,
        USER_EMAIL,
        &git::raw::Time::new(RADICLE_EPOCH, 0),
    )
    .unwrap();
    repo.tag(name, &target, &tagger, message, false)
        .unwrap()
        .into()
}

/// Populate a repository with commits, branches and blobs.
#[must_use]
pub fn populate(repo: &git::raw::Repository, scale: usize) -> Vec<git::fmt::Qualified<'_>> {
    assert!(
        scale <= 8,
        "Scale parameter must be less than or equal to 8"
    );
    if scale == 0 {
        return vec![];
    }
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let mut rng = fastrand::Rng::with_seed(42);
    let mut buffer = vec![0; 1024 * 1024 * scale];
    let mut refs = Vec::new();

    for _ in 0..scale {
        let random = std::iter::repeat_with(|| rng.alphanumeric())
            .take(7)
            .collect::<String>()
            .to_lowercase();
        let name = git::fmt::refname!("feature")
            .join(git::fmt::RefString::try_from(random.as_str()).unwrap());
        let signature = git::raw::Signature::now("Radicle", "radicle@radicle.dev").unwrap();

        rng.fill(&mut buffer);

        let blob = repo.blob(&buffer).unwrap();
        let mut builder = repo.treebuilder(None).unwrap();
        builder.insert("random.txt", blob, 0o100_644).unwrap();
        let tree_oid = builder.write().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let refstr = git::refs::workdir::branch(&name);

        repo.commit(
            Some(&refstr),
            &signature,
            &signature,
            &format!("Initialize new branch {name}"),
            &tree,
            &[&head],
        )
        .unwrap();

        refs.push(git::fmt::Qualified::from_refstr(refstr).unwrap());
    }
    refs
}

/// Generate random fixtures.
pub mod r#gen {
    use super::*;

    /// Generate a random string of the given length.
    pub fn string(length: usize) -> String {
        std::iter::repeat_with(fastrand::alphabetic)
            .take(length)
            .collect::<String>()
    }

    /// Generate a random email.
    #[must_use]
    pub fn email() -> String {
        format!("{}@{}.xyz", string(6), string(6))
    }

    /// Creates a regular repository at the given path with a couple of commits.
    pub fn repository<P: AsRef<Path>>(path: P) -> (git::raw::Repository, git::raw::Oid) {
        let repo = git::raw::Repository::init_opts(
            path,
            git::raw::RepositoryInitOptions::new().external_template(false),
        )
        .unwrap();
        let sig = git::raw::Signature::now(string(6).as_str(), email().as_str()).unwrap();
        let head = git::initial_commit(&repo, &sig).unwrap();
        let tree =
            git::write_tree(Path::new("README"), "Hello World!\n".as_bytes(), &repo).unwrap();
        let oid = git::commit(
            &repo,
            &head,
            git::fmt::refname!("refs/heads/master").as_refstr(),
            string(16).as_str(),
            &sig,
            &tree,
        )
        .unwrap()
        .id();

        // Look, I don't really understand why we have to do this, but we do.
        drop(head);
        drop(tree);

        (repo, oid)
    }
}
