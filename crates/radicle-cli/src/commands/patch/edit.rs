use super::*;

use radicle::cob;
use radicle::cob::Title;
use radicle::cob::patch;
use radicle::crypto;
use radicle::prelude::*;
use radicle::storage::git::Repository;

use crate::terminal as term;

pub fn run(
    patch_id: &PatchId,
    revision_id: Option<patch::RevisionId>,
    target: Option<patch::MergeTarget>,
    message: term::patch::Message,
    profile: &Profile,
    repository: &Repository,
) -> anyhow::Result<()> {
    let signer = term::signer(profile)?;
    let mut patches = term::cob::patches_mut(profile, repository, &signer)?;
    let Ok(mut patch) = patches.get_mut(patch_id) else {
        anyhow::bail!("Patch `{patch_id}` not found");
    };
    let target_only = target.is_some() && !matches!(message, term::patch::Message::Text(_));
    let retarget = target.filter(|target| target != patch.target());
    if let Some(target) = &retarget {
        term::patch::check_target(target, repository, term::warning)?;
    }
    if target_only {
        if let Some(target) = retarget {
            patch.retarget(target)?;
        }
        return Ok(());
    }

    let (title, description) = term::patch::get_edit_message(message, &patch)?;
    if let Some(id) = revision_id {
        return edit_revision(patch, id, title, description);
    }
    edit_root(patch, title, description, retarget)
}

fn edit_root(
    mut patch: patch::PatchMut<
        '_,
        '_,
        '_,
        Repository,
        impl crypto::Signer,
        cob::cache::StoreWriter,
    >,
    title: Title,
    description: String,
    retarget: Option<patch::MergeTarget>,
) -> anyhow::Result<()> {
    // `Action::Edit` carries the title and target together.
    let edit = (title.as_ref() != patch.title() || retarget.is_some())
        .then(|| (title, retarget.unwrap_or_else(|| patch.target().clone())));
    let description = (description != patch.description()).then_some(description);

    if edit.is_none() && description.is_none() {
        return Ok(());
    }

    let (root, _) = patch.root();
    let embeds = patch.embeds().to_owned();
    patch.transaction("Edit root", |tx| {
        if let Some((title, target)) = edit {
            tx.edit(title, target)?;
        }
        if let Some(d) = description {
            tx.edit_revision(root, d, embeds)?;
        }
        Ok(())
    })?;

    Ok(())
}

fn edit_revision(
    mut patch: patch::PatchMut<
        '_,
        '_,
        '_,
        Repository,
        impl crypto::Signer,
        cob::cache::StoreWriter,
    >,
    revision: patch::RevisionId,
    title: Title,
    description: String,
) -> anyhow::Result<()> {
    let embeds = patch.embeds().to_owned();
    let mut message = title.to_string();
    let message = if description.is_empty() {
        message
    } else {
        message.push('\n');
        message.push_str(&description);
        message
    };
    patch.transaction("Edit revision", |tx| {
        tx.edit_revision(revision, message, embeds)?;
        Ok(())
    })?;
    Ok(())
}
