use std::process;

use radicle::cob::patch;
use radicle::git;
use radicle::storage::git::Repository;

use crate::terminal as term;
use crate::terminal::Error;

use super::*;

fn show_patch_diff(patch: &patch::Patch, stored: &Repository) -> anyhow::Result<()> {
    let (from, to) = patch.range()?;
    let range = format!("{from}..{to}");

    process::Command::new("git")
        .current_dir(stored.path())
        .args(["log", "--patch", &range])
        .stdout(process::Stdio::inherit())
        .stderr(process::Stdio::inherit())
        .spawn()?
        .wait()?;

    Ok(())
}

pub fn run(
    patch_id: &PatchId,
    diff: bool,
    verbose: bool,
    quiet: bool,
    profile: &Profile,
    stored: &Repository,
    workdir: Option<&git::raw::Repository>,
) -> anyhow::Result<()> {
    let patches = term::cob::patches(profile, stored)?;
    let loaded = patches
        .get_with_reachability(patch_id)
        .map_err(|e| Error::with_hint(e, "reset the cache with `rad patch cache` and try again"))?;
    let Some(patch) = term::cob::show(profile, &stored.id(), loaded, quiet, |patch| {
        term::patch::show(patch, patch_id, verbose, stored, workdir, profile)
    })?
    else {
        anyhow::bail!("Patch `{patch_id}` not found");
    };

    if diff {
        term::blank();
        show_patch_diff(&patch, stored)?;
        term::blank();
    }
    Ok(())
}
