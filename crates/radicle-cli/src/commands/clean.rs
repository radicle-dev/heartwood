mod args;

use std::ops::ControlFlow;

use radicle::cob::{cache::Remove, issue, patch, store::access::ReadOnly};
use radicle::storage::{ReadStorage, WriteStorage};

use crate::terminal as term;

pub use args::Args;

pub fn run(args: Args, ctx: impl term::Context) -> anyhow::Result<()> {
    let profile = ctx.profile()?;
    let storage = &profile.storage;
    let rid = args.repo;
    let path = storage::git::paths::repository(storage, &rid);

    if !path.exists() {
        anyhow::bail!("repository {rid} was not found");
    }

    if args.no_confirm || term::confirm(format!("Clean {rid}?")) {
        let mut db = term::cob::cache_writer(&profile)?;
        let cleaned = storage.clean(rid)?;
        if !storage.path_of(&rid).exists() {
            Remove::<issue::Issue>::remove_all(&mut db, &rid)?;
            Remove::<patch::Patch>::remove_all(&mut db, &rid)?;
        } else if !cleaned.is_empty() {
            // Removing a namespace can change any object it contributed to.
            let repo = storage.repository(rid)?;
            issue::Cache::open(issue::Issues::open(&repo, ReadOnly)?, db.clone())
                .write_all(|_, _| ControlFlow::Continue(()))?;
            patch::Cache::open(patch::Patches::open(&repo, ReadOnly)?, db)
                .write_all(|_, _| ControlFlow::Continue(()))?;
        }
        for remote in cleaned {
            term::info!("Removed {remote}");
        }
        term::success!("Successfully cleaned {rid}");
    }

    Ok(())
}
