//! Test helpers for constructing and replaying legacy (`FeatureLevel::Tree`) COB entries.

use nonempty::NonEmpty;
use serde::Serialize;

use crate::cob::change::{Storage as _, Template};
use crate::cob::object::Storage as _;
use crate::cob::store::{CobAction, encoding};
use crate::cob::{Embed, Manifest, ObjectId, TypeName};
use crate::crypto::{ExtendedSignature, Signer};
use crate::git;
use crate::git::Oid;
use crate::storage::ReadRepository as _;
use crate::storage::git::Repository;

/// Extract the last `gpgsig` header block (the legacy tree signature) from a commit.
#[must_use]
pub fn extract_tree_signature(commit: &git::raw::Commit) -> String {
    let header = commit.raw_header().unwrap_or_default();
    let mut blocks: Vec<String> = Vec::new();
    let mut inside = false;

    for line in header.lines().skip(1) {
        if let Some(first) = line.strip_prefix("gpgsig ") {
            inside = true;
            blocks.push(format!("{first}\n"));
        } else if let Some(block) = blocks
            .last_mut()
            .filter(|_| inside && line.starts_with(' '))
        {
            block.push_str(line.trim_start_matches(' '));
            block.push('\n');
        } else {
            inside = false;
        }
    }
    blocks
        .pop()
        .expect("commit must contain gpgsig")
        .trim_end()
        .to_owned()
}

/// Recreate an operation as a legacy client would. Removing the declaration
/// changes the tree, so the original author must sign the new tree.
pub fn as_tree_only(repo: &Repository, signer: &impl Signer, oid: Oid) -> Oid {
    let commit = repo.backend.find_commit(oid.into()).unwrap();
    let manifest = repo.manifest_of(&oid).unwrap();
    let legacy = Manifest::new(manifest.type_name, manifest.version);
    let blob = repo
        .backend
        .blob(&serde_json::to_vec(&legacy).unwrap())
        .unwrap();
    let mut builder = repo
        .backend
        .treebuilder(Some(&commit.tree().unwrap()))
        .unwrap();
    builder
        .insert("manifest", blob, git::raw::FileMode::Blob.into())
        .unwrap();
    let tree = repo.backend.find_tree(builder.write().unwrap()).unwrap();
    let tree_sig = ExtendedSignature::try_sign(signer, tree.id().as_bytes())
        .unwrap()
        .to_pem()
        .unwrap();
    let parents: Vec<git::raw::Commit> = commit.parents().collect();
    let parent_refs: Vec<&git::raw::Commit> = parents.iter().collect();

    let buf = repo
        .backend
        .commit_create_buffer(
            &commit.author(),
            &commit.committer(),
            commit.message().unwrap_or_default(),
            &tree,
            &parent_refs,
        )
        .unwrap();

    Oid::from(
        repo.backend
            .commit_signed(
                std::str::from_utf8(&buf).unwrap(),
                tree_sig.trim_end(),
                None,
            )
            .unwrap(),
    )
}

/// Store a new COB entry as a legacy (`FeatureLevel::Tree`) client.
pub fn store_tree_only_entry<A>(
    repo: &Repository,
    signer: &impl Signer,
    type_name: &TypeName,
    parents: Vec<Oid>,
    actions: &[A],
    embeds: Vec<Embed<Oid>>,
) -> Oid
where
    A: CobAction + Serialize,
{
    let resource =
        (*type_name != *crate::cob::identity::TYPENAME).then(|| repo.identity_head().unwrap());
    let related: Vec<Oid> = actions.iter().flat_map(CobAction::parents).collect();
    let contents = NonEmpty::collect(actions.iter().map(|a| encoding::encode(a).unwrap())).unwrap();

    let dual = repo
        .store(
            resource,
            related,
            signer,
            Template {
                version: Default::default(),
                type_name: type_name.clone(),
                tips: parents,
                message: String::from("legacy"),
                embeds,
                contents,
            },
        )
        .unwrap();

    as_tree_only(repo, signer, dual.id)
}

/// Replay `entry`'s tree and tree signature onto `new_parent` with `timestamp`.
///
/// When `resource` is `Some(res_oid)`, `res_oid` is included as a Git parent
/// and the commit message's `Rad-Resource` trailer is rewritten to match
/// `res_oid` (or stripped when `None`).
pub fn reparent_as_tree_only(
    repo: &Repository,
    entry: Oid,
    new_parent: Oid,
    resource: Option<Oid>,
    timestamp: i64,
) -> Oid {
    let orig = repo.backend.find_commit(entry.into()).unwrap();
    let tree = orig.tree().unwrap();
    let tree_sig = extract_tree_signature(&orig);

    let mut parent_commits = vec![repo.backend.find_commit(new_parent.into()).unwrap()];
    if let Some(res_oid) = resource {
        parent_commits.push(repo.backend.find_commit(res_oid.into()).unwrap());
    }
    let parent_refs: Vec<&git::raw::Commit> = parent_commits.iter().collect();

    let orig_msg = orig.message().unwrap_or_default();
    let kept_lines: Vec<&str> = orig_msg
        .lines()
        .filter(|line| !line.starts_with("Rad-Resource:"))
        .collect();
    let mut msg = kept_lines.join("\n").trim_end().to_owned();
    if let Some(res_oid) = resource {
        let has_trailers = kept_lines
            .iter()
            .rev()
            .take_while(|line| !line.is_empty())
            .any(|line| line.starts_with("Rad-Related:"));
        if has_trailers {
            msg.push_str(&format!("\nRad-Resource: {res_oid}\n"));
        } else {
            msg.push_str(&format!("\n\nRad-Resource: {res_oid}\n"));
        }
    } else {
        msg.push('\n');
    }

    let time = git::raw::Time::new(timestamp, 0);
    let author = git::raw::Signature::new("Mallory", "mallory@example.com", &time).unwrap();
    let buf = repo
        .backend
        .commit_create_buffer(&author, &author, &msg, &tree, &parent_refs)
        .unwrap();

    Oid::from(
        repo.backend
            .commit_signed(std::str::from_utf8(&buf).unwrap(), &tree_sig, None)
            .unwrap(),
    )
}

/// Update `signer`'s COB reference for `object` to point to `entry`.
pub fn publish(
    repo: &Repository,
    signer: &impl Signer,
    type_name: &TypeName,
    object: &ObjectId,
    entry: Oid,
) {
    repo.update(signer.public_key(), type_name, object, &entry)
        .unwrap();
}
