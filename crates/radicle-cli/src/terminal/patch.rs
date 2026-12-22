mod common;
mod conflicts;
mod timeline;

use std::fmt;
use std::fmt::Write;
use std::io;
use std::io::IsTerminal as _;

use thiserror::Error;

use radicle::cob;
use radicle::cob::Title;
use radicle::cob::patch;
use radicle::git;
use radicle::patch::{Patch, PatchId};
use radicle::prelude::Profile;
use radicle::storage::git::Repository;
use radicle::storage::{ReadRepository, RepositoryError, WriteRepository as _};

use crate::terminal as term;
use crate::terminal::Element;

pub(crate) use common::*;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Fmt(#[from] fmt::Error),
    #[error(transparent)]
    Target(#[from] patch::UnresolvableHead),
    #[error("git: {0}")]
    Git(#[from] git::raw::Error),
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
}

/// The user supplied `Patch` description.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Message {
    /// Prompt user to write comment in editor.
    #[default]
    Edit,
    /// Don't leave a comment.
    Blank,
    /// Use the following string as comment.
    Text(String),
}

impl Message {
    /// Get the `Message` as a string according to the method.
    pub fn get(self, help: &str) -> std::io::Result<String> {
        let comment = match self {
            Message::Edit => {
                if io::stderr().is_terminal() {
                    term::Editor::comment()
                        .extension("markdown")
                        .initial(help)?
                        .edit()?
                } else {
                    Some(help.to_owned())
                }
            }
            Message::Blank => None,
            Message::Text(c) => Some(c),
        };
        let comment = comment.unwrap_or_default();
        let comment = term::format::html::strip_comments(&comment);
        let comment = comment.trim();

        Ok(comment.to_owned())
    }

    /// Open the editor with the given title and description (if any).
    /// Returns the edited title and description, or nothing if it couldn't be parsed.
    pub fn edit_title_description(
        title: Option<cob::Title>,
        description: Option<String>,
        help: &str,
    ) -> std::io::Result<Option<(Title, String)>> {
        let mut placeholder = String::new();

        if let Some(title) = title {
            placeholder.push_str(title.as_ref());
            placeholder.push('\n');
        }
        if let Some(description) = description
            .as_deref()
            .map(str::trim)
            .filter(|description| !description.is_empty())
        {
            placeholder.push('\n');
            placeholder.push_str(description);
            placeholder.push('\n');
        }
        placeholder.push_str(help);

        let output = Self::Edit.get(&placeholder)?;
        let (title, description) = output.split_once("\n\n").unwrap_or((output.as_str(), ""));

        let Ok(title) = Title::new(title) else {
            return Ok(None);
        };

        Ok(Some((title, description.trim().to_owned())))
    }

    pub fn append(&mut self, arg: &str) {
        if let Message::Text(v) = self {
            v.extend(["\n\n", arg]);
        } else {
            *self = Message::Text(arg.into());
        };
    }
}

impl From<String> for Message {
    fn from(value: String) -> Self {
        Message::Text(value)
    }
}

pub const PATCH_MSG: &str = r#"
<!--
Please enter a patch message for your changes. An empty
message aborts the patch proposal.

The first line is the patch title. The patch description
follows, and must be separated with a blank line, just
like a commit message. Markdown is supported in the title
and description.
-->
"#;

const REVISION_MSG: &str = r#"
<!--
Please enter a comment for your patch update. Leaving this
blank is also okay.
-->
"#;

/// Combine the title and description fields to display to the user.
#[inline]
#[must_use]
pub fn message(title: &str, description: &str) -> String {
    format!("{title}\n\n{description}").trim().to_string()
}

/// Create a helpful default `Patch` message out of one or more commit messages.
fn message_from_commits(name: &str, commits: Vec<git::raw::Commit>) -> Result<String, Error> {
    let mut commits = commits.into_iter().rev();
    let count = commits.len();
    let Some(commit) = commits.next() else {
        return Ok(String::default());
    };
    let commit_msg = commit.message()?.to_string();

    if count == 1 {
        return Ok(commit_msg);
    }

    // Many commits
    let mut msg = String::new();
    writeln!(&mut msg, "<!--")?;
    writeln!(
        &mut msg,
        "This {name} is the combination of {count} commits.",
    )?;
    writeln!(&mut msg, "This is the first commit message:")?;
    writeln!(&mut msg, "-->")?;
    writeln!(&mut msg)?;
    writeln!(&mut msg, "{}", commit_msg.trim_end())?;
    writeln!(&mut msg)?;

    for (i, commit) in commits.enumerate() {
        let commit_msg = commit.message()?.trim_end();
        let commit_num = i + 2;

        writeln!(&mut msg, "<!--")?;
        writeln!(&mut msg, "This is commit message #{commit_num}:")?;
        writeln!(&mut msg, "-->")?;
        writeln!(&mut msg)?;
        writeln!(&mut msg, "{commit_msg}")?;
        writeln!(&mut msg)?;
    }

    Ok(msg)
}

/// Return commits between the merge base and a head.
pub fn patch_commits<'a>(
    repo: &'a git::raw::Repository,
    base: &git::raw::Oid,
    head: &git::raw::Oid,
) -> Result<Vec<git::raw::Commit<'a>>, git::raw::Error> {
    let mut commits = Vec::new();
    let mut revwalk = repo.revwalk()?;
    revwalk.push_range(&format!("{base}..{head}"))?;

    for rev in revwalk {
        let commit = repo.find_commit(rev?)?;
        commits.push(commit);
    }
    Ok(commits)
}

/// The message shown in the editor when creating a `Patch`.
fn create_display_message(
    repo: &git::raw::Repository,
    base: &git::raw::Oid,
    head: &git::raw::Oid,
) -> Result<String, Error> {
    let commits = patch_commits(repo, base, head)?;
    if commits.is_empty() {
        return Ok(PATCH_MSG.trim_start().to_string());
    }

    let summary = message_from_commits("patch", commits)?;
    let summary = summary.trim();

    Ok(format!("{summary}\n{PATCH_MSG}"))
}

/// Get the Patch title and description from the command line arguments, or request it from the
/// user.
///
/// The user can bail out if an empty title is entered.
pub fn get_create_message(
    message: term::patch::Message,
    repo: &git::raw::Repository,
    base: &git::raw::Oid,
    head: &git::raw::Oid,
) -> Result<(Title, String), Error> {
    let display_msg = create_display_message(repo, base, head)?;
    let message = message.get(&display_msg)?;

    let (title, description) = message.split_once('\n').unwrap_or((&message, ""));
    let (title, description) = (title.trim().to_string(), description.trim().to_string());

    let title = Title::new(title.as_str()).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid patch title: {err}"),
        )
    })?;

    Ok((title, description))
}

/// The message shown in the editor when editing a `Patch`.
fn edit_display_message(title: &str, description: &str) -> String {
    format!("{title}\n\n{description}\n{PATCH_MSG}")
        .trim_start()
        .to_string()
}

/// Get a patch edit message.
pub fn get_edit_message(
    patch_message: term::patch::Message,
    patch: &cob::patch::Patch,
) -> io::Result<(Title, String)> {
    let display_msg = edit_display_message(patch.title(), patch.description());
    let patch_message = patch_message.get(&display_msg)?;
    let patch_message = patch_message.replace(PATCH_MSG.trim(), ""); // Delete help message.

    let (title, description) = patch_message
        .split_once('\n')
        .unwrap_or((&patch_message, ""));
    let (title, description) = (title.trim().to_string(), description.trim().to_string());

    let title = Title::new(title.as_str()).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid patch title: {err}"),
        )
    })?;

    Ok((title, description))
}

/// The message shown in the editor when updating a `Patch`.
fn update_display_message(
    repo: &git::raw::Repository,
    last_rev_head: &git::raw::Oid,
    head: &git::raw::Oid,
) -> Result<String, Error> {
    if !repo.graph_descendant_of(*head, *last_rev_head)? {
        return Ok(REVISION_MSG.trim_start().to_string());
    }

    let commits = patch_commits(repo, last_rev_head, head)?;
    if commits.is_empty() {
        return Ok(REVISION_MSG.trim_start().to_string());
    }

    let summary = message_from_commits("patch", commits)?;
    let summary = summary.trim();

    Ok(format!("{summary}\n{REVISION_MSG}"))
}

/// Get a patch update message.
pub fn get_update_message(
    message: term::patch::Message,
    repo: &git::raw::Repository,
    latest: &patch::Revision,
    head: &git::raw::Oid,
) -> Result<String, Error> {
    let display_msg = update_display_message(repo, &latest.head().into(), head)?;
    let message = message.get(&display_msg)?;
    let message = message.trim();

    Ok(message.to_owned())
}

/// List the given commits in a table.
pub fn list_commits(commits: &[git::raw::Commit]) -> anyhow::Result<()> {
    commits
        .iter()
        .map(|commit| {
            let message = commit
                .summary_bytes()
                .unwrap_or_else(|| commit.message_bytes());

            [
                term::format::secondary(term::format::oid(commit.id()).into()),
                term::format::italic(String::from_utf8_lossy(message).to_string()),
            ]
        })
        .collect::<term::Table<2, _>>()
        .print();

    Ok(())
}

/// Print commits ahead and behind.
pub fn print_commits_ahead_behind(
    repo: &git::raw::Repository,
    left: git::raw::Oid,
    right: git::raw::Oid,
) -> anyhow::Result<()> {
    let (ahead, behind) = repo.graph_ahead_behind(left, right)?;

    term::info!(
        "{} commit(s) ahead, {} commit(s) behind",
        term::format::positive(ahead),
        if behind > 0 {
            term::format::negative(behind)
        } else {
            term::format::dim(behind)
        }
    );
    Ok(())
}

/// Compute a revision base unless the caller supplied one explicitly.
pub fn patch_base(
    repo: &Repository,
    target: &patch::MergeTarget,
    head: &git::Oid,
    base: Option<git::Oid>,
) -> Result<git::Oid, Error> {
    if let Some(base) = base {
        return Ok(base);
    }
    let tip = match target {
        patch::MergeTarget::Delegates => {
            repo.canonical_head()
                .map_err(patch::UnresolvableHead::from)?
                .1
        }
        patch::MergeTarget::Branch(_) => target.head(repo)?,
    };
    Ok(repo.merge_base(&tip, head)?)
}

/// Warn about an unresolved explicit target when opening or editing a patch.
/// Resolving the default branch could force a canonical head computation
/// even when the caller supplied an explicit base.
pub fn check_target(
    target: &patch::MergeTarget,
    repo: &Repository,
    warn: impl FnOnce(patch::UnresolvableHead),
) -> Result<(), RepositoryError> {
    if let patch::MergeTarget::Branch(_) = target {
        match target.head(repo) {
            Ok(_) => {}
            Err(patch::UnresolvableHead::Repository(err)) => return Err(err),
            Err(err) => warn(err),
        }
    }
    Ok(())
}

fn unknown_commits(
    err: patch::UnresolvableHead,
    verbose: bool,
) -> Result<term::Line, patch::UnresolvableHead> {
    // The default branch falls back to computing quorum when HEAD is missing.
    // Only a lack of agreement is an expected failure of that computation.
    match &err {
        patch::UnresolvableHead::Repository(RepositoryError::Quorum(cause))
            if cause.is_commit_quorum_unmet() => {}
        patch::UnresolvableHead::Repository(_) => return Err(err),
        patch::UnresolvableHead::MissingRef(_) | patch::UnresolvableHead::Rule(_) => {}
    }

    let message = if verbose {
        format!("unknown ({err})")
    } else {
        "unknown".to_owned()
    };
    Ok(term::Line::new(term::format::dim(message)))
}

// Estimate merge cost from tree deltas and object headers. Computing line
// statistics or detecting renames here could itself cost more than the merge.
const MAX_CHANGED_FILES: usize = 1024;
const MAX_BLOB_SIZE: usize = 256 * 1024;
const MAX_TOTAL_SIZE: usize = 2 * 1024 * 1024;

fn merge_too_large(
    repo: &git::raw::Repository,
    base: git::raw::Oid,
    target: git::Oid,
    head: git::Oid,
) -> Result<bool, git::raw::Error> {
    let base = repo.find_commit(base)?.tree()?;
    let odb = repo.odb()?;
    let mut files = 0;
    let mut bytes = 0;

    // Count both sides of the merge. A file changed on both branches
    // contributes twice, including its original contents each time.
    for tip in [target, head] {
        let tree = repo.find_commit(tip.into())?.tree()?;
        let diff = repo.diff_tree_to_tree(Some(&base), Some(&tree), None)?;
        files += diff.deltas().len();
        if files > MAX_CHANGED_FILES {
            return Ok(true);
        }
        for delta in diff.deltas() {
            for file in [delta.old_file(), delta.new_file()] {
                // Absent files and submodule commits have no local blob.
                if !file.exists() || file.mode() == git::raw::FileMode::Commit {
                    continue;
                }
                let (size, _) = odb.read_header(file.id())?;
                if size > MAX_BLOB_SIZE || bytes + size > MAX_TOTAL_SIZE {
                    return Ok(true);
                }
                bytes += size;
            }
        }
    }
    Ok(false)
}

/// Check the merge against the current target without touching the worktree.
fn conflicts(repo: &git::raw::Repository, target: git::Oid, head: git::Oid) -> Option<term::Line> {
    let clean = || term::Line::new(term::format::positive("none"));
    let base = repo.merge_base(target.into(), head.into()).ok()?;
    if target == base || head == base {
        return Some(clean());
    }
    if merge_too_large(repo, base, target, head).ok()? {
        return Some(term::Line::new(term::format::dim("unknown (too large)")));
    }

    let output = git::run(
        Some(repo.path()),
        [
            "--git-dir=.",
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--messages",
            "-z",
            &target.to_string(),
            &head.to_string(),
        ],
    )
    .ok()?;

    // Git can also exit with 1 for invalid inputs. A completed merge
    // always reports a tree ID, even for conflicts without file entries.
    let mut fields = output.stdout.strip_suffix(&[0])?.split(|b| *b == 0);
    let tree = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    match output.status.code()? {
        0 => Some(clean()),
        1 => {
            let description = conflicts::describe(repo, tree, fields)?;
            Some(term::Line::new(term::format::negative(description)))
        }
        _ => None,
    }
}

pub fn show(
    patch: &Patch,
    id: &PatchId,
    verbose: bool,
    stored: &Repository,
    workdir: Option<&git::raw::Repository>,
    profile: &Profile,
) -> anyhow::Result<()> {
    let (_, revision) = patch.latest();
    let state = patch.state();
    let branches = if let Some(wd) = workdir {
        common::branches(&revision.head(), wd)?
    } else {
        vec![]
    };
    let (ahead_behind, conflicts) = match patch.target().head(stored) {
        Ok(target) => (
            common::ahead_behind(stored.raw(), revision.head(), target)?,
            conflicts(stored.raw(), target, revision.head()),
        ),
        Err(err) => (unknown_commits(err, verbose)?, None),
    };

    let author = patch.author();
    let author = term::format::Author::new(author.id(), profile, verbose);
    let labels = patch.labels().map(|l| l.to_string()).collect::<Vec<_>>();

    let doc = stored.identity_doc()?;
    let target = patch.merge_target_branch(&doc)?;
    let target_branch = if verbose {
        target.to_string()
    } else {
        target
            .as_str()
            .strip_prefix("refs/heads/")
            .unwrap_or(target.as_str())
            .to_string()
    };

    let mut attrs = term::Table::<2, term::Line>::new(term::TableOptions {
        spacing: 2,
        ..term::TableOptions::default()
    });
    attrs.push([
        term::format::tertiary("Title".to_owned()).into(),
        term::format::bold(patch.title().to_owned()).into(),
    ]);
    attrs.push([
        term::format::tertiary("Patch".to_owned()).into(),
        term::format::default(id.to_string()).into(),
    ]);
    attrs.push([
        term::format::tertiary("Author".to_owned()).into(),
        author.line(),
    ]);
    if !labels.is_empty() {
        attrs.push([
            term::format::tertiary("Labels".to_owned()).into(),
            term::format::secondary(labels.join(", ")).into(),
        ]);
    }
    attrs.push([
        term::format::tertiary("Head".to_owned()).into(),
        term::format::secondary(revision.head().to_string()).into(),
    ]);
    attrs.push([
        term::format::tertiary("Base".to_owned()).into(),
        term::format::secondary(revision.base().to_string()).into(),
    ]);
    attrs.push([
        term::format::tertiary("Target".to_owned()).into(),
        term::format::secondary(target_branch).into(),
    ]);
    if !branches.is_empty() {
        attrs.push([
            term::format::tertiary("Branches".to_owned()).into(),
            term::format::yellow(branches.join(", ")).into(),
        ]);
    }
    attrs.push([
        term::format::tertiary("Commits".to_owned()).into(),
        ahead_behind,
    ]);
    if let Some(conflicts) = conflicts {
        attrs.push([
            term::format::tertiary("Conflicts".to_owned()).into(),
            conflicts,
        ]);
    }
    attrs.push([
        term::format::tertiary("Status".to_owned()).into(),
        match state {
            patch::State::Open { .. } => term::format::positive(state.to_string()),
            patch::State::Draft => term::format::dim(state.to_string()),
            patch::State::Archived => term::format::yellow(state.to_string()),
            patch::State::Merged { .. } => term::format::primary(state.to_string()),
        }
        .into(),
    ]);

    let commits = patch_commit_lines(patch, stored)?;
    let description = patch.description().trim();
    let mut widget = term::VStack::default()
        .border(Some(term::colors::FAINT))
        .child(attrs)
        .children(if !description.is_empty() {
            vec![
                term::Label::blank().boxed(),
                term::textarea(description).boxed(),
            ]
        } else {
            vec![]
        })
        .divider()
        .children(commits.into_iter().map(|l| l.boxed()))
        .divider();

    for line in timeline::timeline(profile, patch, verbose) {
        widget.push(line);
    }

    if verbose {
        for (id, comment) in revision.replies() {
            let hstack = term::comment::header(id, comment, profile);

            widget = widget.divider();
            widget.push(hstack);
            widget.push(term::textarea(comment.body()).wrap(60));
        }
    }
    widget.print();

    Ok(())
}

fn patch_commit_lines(
    patch: &patch::Patch,
    stored: &Repository,
) -> anyhow::Result<Vec<term::Line>> {
    let (from, to) = patch.range()?;
    let mut lines = Vec::new();

    for commit in patch_commits(stored.raw(), &from.into(), &to.into())? {
        lines.push(term::Line::spaced([
            term::label(term::format::secondary::<String>(
                term::format::oid(commit.id()).into(),
            )),
            term::label(term::format::default(
                commit.summary()?.unwrap_or_default().to_owned(),
            )),
        ]));
    }
    Ok(lines)
}

#[cfg(test)]
mod test {
    use super::*;
    use radicle::git::canonical::error::QuorumError;
    use radicle::git::fmt::refname;
    use radicle::test::fixtures;
    use std::path;

    #[test]
    fn large_merges_are_skipped_unless_the_history_is_linear() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, base) = fixtures::repository(&tmp);
        let sig = repo.signature().unwrap();
        let parent = repo.find_commit(base).unwrap();
        let commit = |tree: &git::raw::Tree| {
            git::Oid::from(
                repo.commit(None, &sig, &sig, "change", tree, &[&parent])
                    .unwrap(),
            )
        };
        let large = commit(
            &git::write_tree(path::Path::new("big"), &vec![0; MAX_BLOB_SIZE + 1], &repo).unwrap(),
        );
        let small = commit(&git::write_tree(path::Path::new("big"), b"small", &repo).unwrap());

        assert!(
            conflicts(&repo, base.into(), large)
                .unwrap()
                .to_string()
                .contains("none")
        );
        for (target, head) in [(large, small), (small, large)] {
            assert!(
                conflicts(&repo, target, head)
                    .unwrap()
                    .to_string()
                    .contains("unknown (too large)")
            );
        }

        let files = |count, size| {
            let mut builder = repo.treebuilder(None).unwrap();
            let blob = repo.blob(&vec![0; size]).unwrap();
            for n in 0..count {
                builder.insert(format!("file-{n}"), blob, 0o100644).unwrap();
            }
            commit(&repo.find_tree(builder.write().unwrap()).unwrap())
        };
        let wide = files(MAX_CHANGED_FILES + 1, 0);
        let heavy = files(MAX_TOTAL_SIZE / MAX_BLOB_SIZE + 1, MAX_BLOB_SIZE);
        assert!(merge_too_large(&repo, base, small, wide).unwrap());
        assert!(merge_too_large(&repo, base, small, heavy).unwrap());
        assert!(!merge_too_large(&repo, base, small, files(1, MAX_BLOB_SIZE)).unwrap());
    }

    #[test]
    fn omit_conflicts_when_merge_base_is_unavailable() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, head) = fixtures::repository(&tmp);
        let blob = repo.blob(b"not a commit").unwrap();
        assert!(conflicts(&repo, head.into(), blob.into()).is_none());
    }

    #[test]
    fn unknown_commits_propagates_repository_failures() {
        for verbose in [false, true] {
            let git = git::raw::Error::from_str("failed to read reference");
            let err = patch::UnresolvableHead::Repository(RepositoryError::Git(git));
            assert!(unknown_commits(err, verbose).is_err());

            let cause = QuorumError::DifferentTypes {
                refname: "refs/heads/main".into(),
            };
            let err = patch::UnresolvableHead::Repository(cause.into());
            assert!(unknown_commits(err, verbose).is_err());
        }
    }

    fn commit(
        repo: &git::raw::Repository,
        branch: &git::fmt::RefStr,
        parent: &git::raw::Oid,
        msg: &str,
    ) -> git::raw::Oid {
        let sig = git::raw::Signature::new(
            "anonymous",
            "anonymous@radicle.example.com",
            &git::raw::Time::new(0, 0),
        )
        .unwrap();
        let head = repo.find_commit(*parent).unwrap();
        let tree =
            git::write_tree(path::Path::new("README"), "Hello World!\n".as_bytes(), repo).unwrap();

        let branch = git::refs::branch(branch);
        let commit = git::commit(repo, &head, &branch, msg, &sig, &tree).unwrap();

        commit.id()
    }

    #[test]
    fn create_display_message() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (repo, commit_0) = fixtures::repository(&tmpdir);
        let commit_1 = commit(
            &repo,
            &refname!("feature"),
            &commit_0,
            "Commit 1\n\nDescription\n",
        );
        let commit_2 = commit(
            &repo,
            &refname!("feature"),
            &commit_1,
            "Commit 2\n\nDescription\n",
        );

        let res = super::create_display_message(&repo, &commit_0, &commit_0).unwrap();
        assert_eq!(
            "\
            <!--\n\
            Please enter a patch message for your changes. An empty\n\
            message aborts the patch proposal.\n\
            \n\
            The first line is the patch title. The patch description\n\
            follows, and must be separated with a blank line, just\n\
            like a commit message. Markdown is supported in the title\n\
            and description.\n\
            -->\n\
            ",
            res
        );

        let res = super::create_display_message(&repo, &commit_0, &commit_1).unwrap();
        assert_eq!(
            "\
            Commit 1\n\
            \n\
            Description\n\
            \n\
            <!--\n\
            Please enter a patch message for your changes. An empty\n\
            message aborts the patch proposal.\n\
            \n\
            The first line is the patch title. The patch description\n\
            follows, and must be separated with a blank line, just\n\
            like a commit message. Markdown is supported in the title\n\
            and description.\n\
            -->\n\
            ",
            res
        );

        let res = super::create_display_message(&repo, &commit_0, &commit_2).unwrap();
        assert_eq!(
            "\
            <!--\n\
            This patch is the combination of 2 commits.\n\
            This is the first commit message:\n\
            -->\n\
            \n\
            Commit 1\n\
            \n\
            Description\n\
            \n\
            <!--\n\
            This is commit message #2:\n\
            -->\n\
            \n\
            Commit 2\n\
            \n\
            Description\n\
            \n\
            <!--\n\
            Please enter a patch message for your changes. An empty\n\
            message aborts the patch proposal.\n\
            \n\
            The first line is the patch title. The patch description\n\
            follows, and must be separated with a blank line, just\n\
            like a commit message. Markdown is supported in the title\n\
            and description.\n\
            -->\n\
            ",
            res
        );
    }

    #[test]
    fn edit_display_message() {
        let res = super::edit_display_message("title", "The patch description.");
        assert_eq!(
            "\
            title\n\
            \n\
            The patch description.\n\
            \n\
            <!--\n\
            Please enter a patch message for your changes. An empty\n\
            message aborts the patch proposal.\n\
            \n\
            The first line is the patch title. The patch description\n\
            follows, and must be separated with a blank line, just\n\
            like a commit message. Markdown is supported in the title\n\
            and description.\n\
            -->\n\
            ",
            res
        );
    }

    #[test]
    fn update_display_message() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (repo, commit_0) = fixtures::repository(&tmpdir);

        let commit_1 = commit(&repo, &refname!("feature"), &commit_0, "commit 1\n");
        let commit_2 = commit(&repo, &refname!("feature"), &commit_1, "commit 2\n");
        let commit_squashed = commit(
            &repo,
            &refname!("squashed-feature"),
            &commit_0,
            "commit squashed",
        );

        let res = super::update_display_message(&repo, &commit_1, &commit_1).unwrap();
        assert_eq!(
            "\
            <!--\n\
            Please enter a comment for your patch update. Leaving this\n\
            blank is also okay.\n\
            -->\n\
            ",
            res
        );

        let res = super::update_display_message(&repo, &commit_1, &commit_2).unwrap();
        assert_eq!(
            "\
            commit 2\n\
            \n\
            <!--\n\
            Please enter a comment for your patch update. Leaving this\n\
            blank is also okay.\n\
            -->\n\
            ",
            res
        );

        let res = super::update_display_message(&repo, &commit_1, &commit_squashed).unwrap();
        assert_eq!(
            "\
            <!--\n\
            Please enter a comment for your patch update. Leaving this\n\
            blank is also okay.\n\
            -->\n\
            ",
            res
        );
    }
}
