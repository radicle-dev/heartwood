//! Re-evaluate issues and patches under the author reachability rules.
use crate::cob::cache::{Error, MigrateCallback, MigrateProgress, Progress, StoreWriter, Update};
use crate::cob::{issue, patch, store::access::ReadOnly};
use crate::storage::{IdentityLookup, ReadStorage, git::Storage};

pub fn run(
    cache: &mut StoreWriter,
    storage: &Storage,
    migration: &Progress,
    callback: &mut dyn MigrateCallback,
) -> Result<usize, Error> {
    cache.db.execute(include_str!("4.sql"))?;
    rebuild(cache, storage, migration, callback).map_err(Error::Rebuild)
}

fn rebuild(
    cache: &mut StoreWriter,
    storage: &Storage,
    migration: &Progress,
    callback: &mut dyn MigrateCallback,
) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
    let repos = storage.repositories()?.infos;
    let mut rows = Progress::new(repos.len());
    callback.progress(MigrateProgress {
        migration,
        rows: &rows,
    });
    // The schema is already empty and the migration owns the transaction.
    for info in repos {
        let repo = storage.repository(info.rid)?;
        let mut context = IdentityLookup::default();
        let issues = issue::Issues::open(&repo, ReadOnly)?;
        for issue in issues.all_with_reachability_in(&mut context)? {
            cache.update_loaded(&info.rid, &issue)?;
        }
        let patches = patch::Patches::open(&repo, ReadOnly)?;
        for patch in patches.all_with_reachability_in(&mut context)? {
            cache.update_loaded(&info.rid, &patch)?;
        }
        rows.inc();
        callback.progress(MigrateProgress {
            migration,
            rows: &rows,
        });
    }
    Ok(rows.current())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::cob::cache::migrate;
    use crate::cob::issue::cache::Issues as _;
    use crate::cob::patch::cache::Patches as _;
    use crate::cob::{ObjectId, Title};
    use crate::crypto::Signer as _;
    use crate::storage::ReadRepository as _;
    use crate::test::{cob, setup::NodeWithRepo};
    use std::ops::ControlFlow;

    #[test]
    fn rebuild_from_storage() {
        let alice = NodeWithRepo::default();
        let bob = crate::crypto::SigningKey::mock(2);
        let repo = &*alice.repo;
        let mut issues = issue::Cache::no_cache(repo, &bob).unwrap();
        let issue = *issues
            .create(Title::new("Bug").unwrap(), "Details", &[], &[], [])
            .unwrap()
            .id();
        let mut patches = patch::Cache::no_cache(repo, &bob).unwrap();
        let branch = alice.repo.checkout().branch_with([("README", b"Fix")]);
        let patch = *patches
            .create(
                Title::new("Fix").unwrap(),
                "Details",
                patch::MergeTarget::Delegates,
                branch.base,
                branch.oid,
                &[],
            )
            .unwrap()
            .id();
        let legacy = |ty: &crate::cob::TypeName, id: ObjectId| {
            let root = cob::as_tree_only(repo, &bob, *id);
            let id = root.into();
            cob::publish(repo, &alice.signer, ty, &id, root);
            id
        };
        let pruned_issue = legacy(&issue::TYPENAME, issue);
        let pruned_patch = legacy(&patch::TYPENAME, patch);

        let mut db = StoreWriter::memory().unwrap();
        db.migrate_to(3, &alice.storage, migrate::ignore).unwrap();
        // An in-place migration preserves indexes on the existing tables.
        db.db
            .execute(
                "CREATE INDEX test_issues ON issues(id);
                       CREATE INDEX test_patches ON patches(id)",
            )
            .unwrap();
        // These stale values cannot be deserialized. Migration must replay Git.
        db.db
            .execute(format!(
                "INSERT INTO issues VALUES ('{pruned_issue}', '{}', '{{}}');
                 INSERT INTO patches VALUES ('{pruned_patch}', '{}', '{{}}');",
                repo.id(),
                repo.id()
            ))
            .unwrap();
        // A failed inventory scan must roll back both the schema and data.
        let invalid = alice.storage.path().join("invalid");
        std::fs::create_dir(&invalid).unwrap();
        assert!(db.migrate(&alice.storage, migrate::ignore).is_err());
        assert_eq!(db.version().unwrap(), 3);
        assert_eq!(
            db.db
                .prepare("SELECT 1 FROM issues WHERE issue = '{}'")
                .unwrap()
                .next()
                .unwrap(),
            sqlite::State::Row
        );
        std::fs::remove_dir(invalid).unwrap();
        assert_eq!(db.migrate(&alice.storage, migrate::ignore).unwrap(), 4);
        assert_eq!(
            db.db
                .prepare(
                    "SELECT name FROM sqlite_schema WHERE name IN ('test_issues', 'test_patches')"
                )
                .unwrap()
                .into_iter()
                .count(),
            2
        );
        let issues = issue::Cache::reader(
            issue::Issues::open(repo, ReadOnly).unwrap(),
            db.clone().read_only(),
        );
        let patches = patch::Cache::reader(
            patch::Patches::open(repo, ReadOnly).unwrap(),
            db.clone().read_only(),
        );
        assert_eq!(issues.list().unwrap().count(), 2);
        assert_eq!(patches.list().unwrap().count(), 2);
        assert_eq!(issues.counts().unwrap().total(), 1);
        assert_eq!(patches.counts().unwrap().total(), 1);
        assert!(issues.get(&issue).unwrap().is_some());
        assert!(patches.get(&patch).unwrap().is_some());
        assert!(issues.get(&pruned_issue).unwrap().is_none());
        assert!(patches.get(&pruned_patch).unwrap().is_none());
        let missing = [*bob.public_key()].into_iter().collect();
        let issue = issues.get_with_reachability(&pruned_issue).unwrap();
        let patch = patches.get_with_reachability(&pruned_patch).unwrap();
        assert!(issue.object.is_none());
        assert!(patch.object.is_none());
        assert_eq!(issue.unreachable_authors, missing);
        assert_eq!(patch.unreachable_authors, missing);
        assert!(issues.list().unwrap().any(|row| row.unwrap() == issue));
        assert!(patches.list().unwrap().any(|row| row.unwrap() == patch));

        // A subsequent manual rebuild must retain the same pruned rows.
        issue::Cache::open(issue::Issues::open(repo, ReadOnly).unwrap(), db.clone())
            .write_all(|_, _| ControlFlow::Continue(()))
            .unwrap();
        patch::Cache::open(patch::Patches::open(repo, ReadOnly).unwrap(), db)
            .write_all(|_, _| ControlFlow::Continue(()))
            .unwrap();
        assert_eq!(issues.get_with_reachability(&pruned_issue).unwrap(), issue);
        assert_eq!(patches.get_with_reachability(&pruned_patch).unwrap(), patch);
    }
}
