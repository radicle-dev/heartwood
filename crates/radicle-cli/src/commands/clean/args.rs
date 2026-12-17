use clap::Parser;

use radicle::prelude::RepoId;

const ABOUT: &str = "Remove unused remotes from a repository";

const LONG_ABOUT: &str = r#"
Removes all unused remotes from a repository.

Keeps local references, and those of delegates.
References of delegates may still be needed to verify the identity history.
Also keeps references for authors whose COB refs are still needed.
Removes the other remotes.

If there are no local signed references,
removes the entire repository.

Note that remotes will still be fetched as long as they are
followed and/or the follow scope is "all".
"#;

#[derive(Debug, Parser)]
#[command(about = ABOUT, long_about = LONG_ABOUT, disable_version_flag = true)]
pub struct Args {
    /// Operate on the given repository
    #[arg(value_name = "RID")]
    pub(super) repo: RepoId,

    /// Do not ask for confirmation before removal
    #[arg(long)]
    pub(super) no_confirm: bool,
}
