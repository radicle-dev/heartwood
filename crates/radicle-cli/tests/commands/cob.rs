use std::path::Path;

use crate::util::environment::Environment;
use radicle::cob::store::access::{ReadOnly, WriteAs};
use radicle::node::Handle;

#[test]
fn rad_cob_create() {
    Environment::alice(["rad-init", "rad-cob-create"]);
}

#[test]
fn rad_cob_update() {
    Environment::alice(["rad-init", "rad-cob-update"]);
}

#[test]
fn rad_cob_update_identity() {
    Environment::alice(["rad-init", "rad-cob-update-identity"]);
}

#[test]
#[cfg(not(windows))]
fn rad_cob_multiset() {
    // `rad-cob-multiset` is a `jq` script, which requires `jq` to be installed.
    // We test whether `jq` is installed, and have this test succeed if it is not.
    // Programmatic skipping of tests is not supported as of 2024-08.
    if !crate::program_reports_version("jq") {
        return;
    }

    let mut environment = Environment::new();
    let profile = environment.profile("alice");
    environment.repository(&profile);

    // Copy over the script that implements the multiset COB.
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/rad-cob-multiset"),
        environment.work(&profile).join("rad-cob-multiset"),
    )
    .unwrap();

    environment
        .tests(["rad-init", "rad-cob-multiset"], &profile)
        .unwrap();
}

#[test]
fn rad_cob_log() {
    Environment::alice(["rad-init", "rad-cob-log"]);
}

#[test]
fn rad_cob_show() {
    Environment::alice(["rad-init", "rad-cob-show"]);
}

#[test]
fn rad_cob_migrate() {
    let mut environment = Environment::new();
    let profile = environment.profile("alice");
    let home = &profile.home;

    // Start with the actual previous schema, including the NOT NULL columns.
    std::fs::remove_file(home.cobs().join(radicle::cob::cache::COBS_DB_FILE)).unwrap();
    home.cobs_db_mut()
        .unwrap()
        .migrate_to(3, &profile.storage, radicle::cob::migrate::ignore)
        .unwrap();

    environment.repository(&profile);

    environment
        .tests(["rad-init", "rad-cob-migrate"], &profile)
        .unwrap();
}

#[test]
fn rad_cob_operations() {
    Environment::alice(["rad-init", "rad-cob-operations"]);
}

#[test]
fn cob_replication() {
    let mut environment = Environment::new();
    let working = tempfile::tempdir().unwrap();
    let mut alice = environment.node("alice");
    let bob = environment.node("bob");

    let rid = alice.project("heartwood", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let events = alice.handle.events();

    alice.handle.follow(bob.id, None).unwrap();
    alice.connect(&bob);

    bob.routes_to(&[(rid, alice.id)]);
    bob.fork(rid, working.path()).unwrap();

    // Wait for Alice to fetch the clone refs.
    events
        .wait(
            |e| {
                matches!(
                    e,
                    radicle::node::Event::RefsFetched { updated, .. }
                    if updated.iter().any(|u| matches!(u, radicle::storage::RefUpdate::Created { .. }))
                )
                .then_some(())
            },
            std::time::Duration::from_secs(6),
        )
        .unwrap();

    let bob_repo = radicle::storage::ReadStorage::repository(&bob.storage, rid).unwrap();
    let mut bob_issues =
        radicle::cob::issue::Issues::open(&bob_repo, WriteAs::new(&bob.signer)).unwrap();
    let mut bob_cache = radicle::cob::cache::InMemory::default();
    let issue = bob_issues
        .create(
            radicle::cob::Title::new("Something's fishy").unwrap(),
            "I don't know what it is",
            &[],
            &[],
            [],
            &mut bob_cache,
        )
        .unwrap();
    log::debug!(target: "test", "Issue {} created", issue.id());

    // Make sure that Bob's issue refs announcement has a different timestamp than his fork's
    // announcement; otherwise, Alice will consider it stale.
    std::thread::sleep(std::time::Duration::from_millis(3));

    bob.handle.announce_refs_for(rid, [bob.id]).unwrap();

    // Wait for Alice to fetch the issue refs.
    events
        .iter()
        .find(|e| matches!(e, radicle::node::Event::RefsFetched { .. }))
        .unwrap();

    let alice_repo = radicle::storage::ReadStorage::repository(&alice.storage, rid).unwrap();
    let alice_issues = radicle::cob::issue::Issues::open(&alice_repo, ReadOnly).unwrap();
    let alice_issue = alice_issues.get(issue.id()).unwrap().unwrap();

    assert_eq!(alice_issue.title(), "Something's fishy");
}

#[test]
fn cob_deletion() {
    use radicle::issue::cache::Issues as _;

    let mut environment = Environment::new();
    let working = tempfile::tempdir().unwrap();
    let mut alice = environment.node("alice");
    let bob = environment.node("bob");

    let rid = alice.project("heartwood", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice
        .handle
        .seed(rid, radicle::node::policy::Scope::All)
        .unwrap();
    bob.handle
        .seed(rid, radicle::node::policy::Scope::All)
        .unwrap();

    let alice_repo = radicle::storage::ReadStorage::repository(&alice.storage, rid).unwrap();
    let mut alice_issues =
        radicle::cob::issue::Cache::no_cache(&alice_repo, &alice.signer).unwrap();
    let issue = alice_issues
        .create(
            radicle::cob::Title::new("Something's fishy").unwrap(),
            "I don't know what it is",
            &[],
            &[],
            [],
        )
        .unwrap();
    let issue_id = *issue.id();
    log::debug!(target: "test", "Issue {issue_id} created");

    alice.connect(&bob);
    bob.routes_to(&[(rid, alice.id)]);

    bob.rad("clone", &[rid.to_string().as_str()], working.path())
        .unwrap();

    let bob_repo = radicle::storage::ReadStorage::repository(&bob.storage, rid).unwrap();
    let bob_issues = radicle::cob::issue::Issues::open(&bob_repo, ReadOnly).unwrap();
    assert!(bob_issues.get(&issue_id).unwrap().is_some());

    let mut alice_issues =
        radicle::cob::issue::Cache::no_cache(&alice_repo, &alice.signer).unwrap();
    alice_issues.remove(&issue_id).unwrap();
    assert!(alice_issues.get(&issue_id).unwrap().is_none());

    log::debug!(target: "test", "Removing issue..");

    radicle::assert_matches!(
        bob.handle
            .fetch(rid, alice.id, radicle::node::DEFAULT_TIMEOUT, None)
            .unwrap(),
        radicle::node::FetchResult::Success { .. }
    );
    let bob_repo = radicle::storage::ReadStorage::repository(&bob.storage, rid).unwrap();
    let bob_issues = radicle::cob::issue::Issues::open(&bob_repo, ReadOnly).unwrap();
    assert!(bob_issues.get(&issue_id).unwrap().is_none());
}

#[test]
fn list_marks_unreachable_authors() {
    use radicle::cob::{Title, cache::Update as _, issue, patch};
    use radicle::prelude::*;

    let mut env = Environment::new();
    let mut alice = env.node("alice");
    let bob = env.node("bob");
    let rid = alice.project("heartwood", "");
    let repo = alice.storage.repository(rid).unwrap();
    let mut issues = issue::Cache::no_cache(&repo, &alice.secret_key).unwrap();
    let mut patches = patch::Cache::no_cache(&repo, &alice.secret_key).unwrap();
    let head = repo.head().unwrap().1;
    let base = repo
        .backend
        .find_commit(head.into())
        .unwrap()
        .parent_id(0)
        .unwrap();
    let mut cache = alice.home.cobs_db_mut().unwrap();

    // Both rows are complete in storage. Only the cached evaluation differs.
    for (title, authors) in [("Complete", [].into()), ("Incomplete", [bob.id].into())] {
        let title = Title::new(title).unwrap();
        let issue = issues
            .create(title.clone(), "Details", &[], &[], [])
            .unwrap();
        let patch = patches
            .create(
                title,
                "Details",
                patch::MergeTarget::Delegates,
                base,
                head,
                &[],
            )
            .unwrap();
        cache
            .update(&rid, issue.id(), Some(&*issue), &authors)
            .unwrap();
        cache
            .update(&rid, patch.id(), Some(&*patch), &authors)
            .unwrap();
    }

    for command in ["issue", "patch"] {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_rad"))
            .env("RAD_HOME", alice.home.path())
            .env_remove("CLICOLOR_FORCE")
            .args([command, "--repo", &rid.to_string()])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let output = String::from_utf8(result.stdout).unwrap();
        let row = |title: &str| output.lines().find(|line| line.contains(title)).unwrap();
        assert!(row("Incomplete").starts_with("│ ! "), "{output}");
        assert!(row("Complete").starts_with("│ ● "), "{output}");
    }
}

#[test]
fn show_suggests_following_unreachable_authors() {
    use radicle::cob::{Title, issue, patch};
    use radicle::git::refs::storage::cob_with_namespace;
    use radicle::issue::cache::Issues as _;
    use radicle::node::policy::Scope;
    use radicle::patch::cache::Patches as _;
    use radicle::prelude::*;

    let mut env = Environment::new();
    let mut alice = env.node("alice");
    let bob = env.node("bob");
    let rid = alice.project("heartwood", "");
    let repo = alice.storage.repository(rid).unwrap();
    let mut issues = alice.home.issues_mut(&repo, &bob.secret_key).unwrap();
    let issue = *issues
        .create(Title::new("Bug report").unwrap(), "Details", &[], &[], [])
        .unwrap()
        .id();
    let mut patches = alice.home.patches_mut(&repo, &bob.secret_key).unwrap();
    let head = repo.head().unwrap().1;
    let base = repo
        .backend
        .find_commit(head.into())
        .unwrap()
        .parent_id(0)
        .unwrap();
    let patch = *patches
        .create(
            Title::new("Bug fix").unwrap(),
            "Details",
            patch::MergeTarget::Delegates,
            base,
            head,
            &[],
        )
        .unwrap()
        .id();

    // Only tree-signed changes need a supporting ref from their author.
    let legacy = |ty: &radicle::cob::TypeName, id: radicle::cob::ObjectId| {
        let root = radicle::test::cob::as_tree_only(&repo, &bob.secret_key, *id);
        let id = root.into();
        radicle::test::cob::publish(&repo, &bob.secret_key, ty, &id, root);
        id
    };
    let issue = legacy(&issue::TYPENAME, issue);
    let patch = legacy(&patch::TYPENAME, patch);
    repo.sign_refs(&bob.secret_key).unwrap();
    issues.write(&issue).unwrap();
    patches.write(&patch).unwrap();

    for (command, ty, id, title) in [
        ("issue", &*issue::TYPENAME, issue, "Bug report"),
        ("patch", &*patch::TYPENAME, patch, "Bug fix"),
    ] {
        let show = |quiet: bool, success: bool| {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_rad"));
            cmd.env("RAD_HOME", alice.home.path()).args([
                command,
                "show",
                &id.to_string(),
                "--repo",
                &rid.to_string(),
            ]);
            if quiet {
                cmd.arg("--quiet");
            }
            let result = cmd.output().unwrap();
            assert_eq!(result.status.success(), success, "{result:?}");
            String::from_utf8(result.stdout).unwrap()
        };
        alice.policies.seed(&rid, Scope::Followed).unwrap();
        assert!(!show(false, true).contains("rad follow "));

        // Only Alice's namespace still points to Bob's object.
        let name = cob_with_namespace(&bob.id, ty, &id);
        let other = cob_with_namespace(&alice.id, ty, &id);
        repo.backend
            .find_reference(&name)
            .unwrap()
            .rename(&other, false, "test")
            .unwrap();
        // An out-of-band ref change cannot mix fresh hints with stale content.
        let output = show(false, true);
        assert!(output.contains(title), "{output}");
        assert!(!output.contains("rad follow "), "{output}");
        if ty == &*issue::TYPENAME {
            issues.write(&issue).unwrap();
        } else {
            patches.write(&patch).unwrap();
        }
        let output = show(false, false);
        assert!(output.contains("root was pruned"), "{output}");
        assert!(!output.contains(title), "{output}");
        assert!(output.contains("unreachable"), "{output}");
        assert_eq!(output.matches("rad follow ").count(), 1, "{output}");
        assert!(output.contains(&format!("rad follow {}", Did::from(bob.id))));
        assert!(!show(true, false).contains("rad follow "));

        alice.policies.follow(&bob.id, None).unwrap();
        assert!(!show(false, false).contains("rad follow "));
        alice.policies.unfollow(&bob.id).unwrap();
        alice.policies.seed(&rid, Scope::All).unwrap();
        assert!(!show(false, false).contains("rad follow "));

        // The missing authors must also come from the cache.
        alice.policies.seed(&rid, Scope::Followed).unwrap();
        repo.backend
            .find_reference(&other)
            .unwrap()
            .delete()
            .unwrap();
        let output = show(false, false);
        assert!(output.contains("root was pruned"), "{output}");
        assert!(output.contains("rad follow "), "{output}");

        alice.policies.seed(&rid, Scope::All).unwrap();
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_rad"))
            .env("RAD_HOME", alice.home.path())
            .args([
                "cob",
                "restore",
                "--repo",
                &rid.to_string(),
                "--type",
                &ty.to_string(),
                "--object",
                &id.to_string(),
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        alice.policies.seed(&rid, Scope::Followed).unwrap();
        let output = show(false, true);
        assert!(output.contains(title), "{output}");
        assert!(!output.contains("rad follow "), "{output}");
    }

    // Only Bob's ref remains for both objects. Cleaning his namespace
    // must evict both cached objects.
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_rad"))
        .env("RAD_HOME", alice.home.path())
        .args(["clean", &rid.to_string(), "--no-confirm"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(issues.list().unwrap().count(), 0);
    assert_eq!(patches.list().unwrap().count(), 0);
}

#[test]
fn rad_cob_restore() {
    use radicle::git;
    use radicle::node::policy::Scope;
    use radicle::prelude::*;
    use radicle::storage::refs::{Refs, sigrefs::git::Committer};

    let mut env = Environment::new();
    let mut alice = env.node("alice");
    let bob = env.node("bob");
    let carol = env.node("carol");
    let dave = env.node("dave");
    let rid = alice.project("heartwood", "");
    let repo = alice.storage.repository(rid).unwrap();
    let first = repo.head().unwrap().1;
    let latest = repo.identity_head().unwrap();
    let object = first.into();
    let name = |id| git::refs::storage::cob_with_namespace(&id, &radicle::issue::TYPENAME, &object);
    let sign = |node: &radicle_node::test::node::Node, target: Option<git::Oid>| {
        let mut refs = Refs::new();
        refs.insert(
            git::refs::storage::IDENTITY_ROOT.to_ref_string(),
            repo.identity_root().unwrap(),
        );
        if let Some(target) = target {
            refs.insert(name(node.id).strip_namespace().to_ref_string(), target);
        }
        refs.save(
            node.id,
            Committer::from_env_or_now(&node.id),
            &repo,
            &node.secret_key,
        )
        .unwrap();
    };
    let restore = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_rad"))
            .env("RAD_HOME", alice.home.path())
            .args([
                "cob",
                "restore",
                "--repo",
                &rid.to_string(),
                "--type",
                "xyz.radicle.issue",
                "--object",
                &object.to_string(),
            ])
            .output()
            .unwrap()
    };
    let target = |id| {
        repo.backend
            .find_reference(&name(id))
            .ok()
            .and_then(|r| r.target())
    };

    alice.policies.seed(&rid, Scope::Followed).unwrap();
    sign(&bob, None);
    let result = restore();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("not found in signed refs history"));

    sign(&bob, Some(first));
    sign(&bob, Some(latest));
    sign(&bob, None);
    sign(&carol, Some(first));
    sign(&dave, Some(latest));
    alice.policies.follow(&bob.id, None).unwrap();

    // Restore Bob even though Carol and Dave still need to be followed.
    let result = restore();
    assert!(!result.status.success());
    let output = String::from_utf8_lossy(&result.stdout);
    assert_eq!(output.matches("rad follow ").count(), 2, "{output}");
    for id in [carol.id, dave.id] {
        assert!(output.contains(&format!("rad follow {}", Did::from(id))));
        assert_eq!(target(id), None);
    }
    assert_eq!(target(bob.id), Some(latest.into()));

    // Keep an existing ref even if its signed tip has changed.
    sign(&bob, Some(first));
    alice.policies.seed(&rid, Scope::All).unwrap();
    let result = restore();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(target(bob.id), Some(latest.into()));
    assert_eq!(target(carol.id), Some(first.into()));
    assert_eq!(target(dave.id), Some(latest.into()));

    // A missing target must not cause a fallback or prevent other restores.
    for id in [bob.id, carol.id] {
        repo.backend
            .find_reference(&name(id))
            .unwrap()
            .delete()
            .unwrap();
    }
    let missing = "1111111111111111111111111111111111111111".parse().unwrap();
    sign(&bob, Some(missing));
    let result = restore();
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stdout).contains(&missing.to_string()),
        "{result:?}"
    );
    assert_eq!(target(bob.id), None);
    assert_eq!(target(carol.id), Some(first.into()));
}

#[test]
fn rad_cob_restore_user() {
    use radicle::git;
    use radicle::node::policy::Scope;
    use radicle::prelude::*;
    use radicle::storage::refs::{Refs, sigrefs::git::Committer};

    let mut env = Environment::new();
    let mut alice = env.node("alice");
    let bob = env.node("bob");
    let rid = alice.project("heartwood", "");
    let repo = alice.storage.repository(rid).unwrap();
    let first = repo.head().unwrap().1;
    let latest = repo.identity_head().unwrap();
    let user = Did::from(bob.id);
    let issue =
        git::refs::storage::cob_with_namespace(&bob.id, &radicle::issue::TYPENAME, &first.into());
    let patch =
        git::refs::storage::cob_with_namespace(&bob.id, &radicle::patch::TYPENAME, &latest.into());
    let sign = |entries: &[(&git::fmt::Namespaced, git::Oid)]| {
        let mut refs = Refs::new();
        refs.insert(
            git::refs::storage::IDENTITY_ROOT.to_ref_string(),
            repo.identity_root().unwrap(),
        );
        for (name, target) in entries {
            refs.insert(name.strip_namespace().to_ref_string(), *target);
        }
        refs.save(
            bob.id,
            Committer::from_env_or_now(&bob.id),
            &repo,
            &bob.secret_key,
        )
        .unwrap();
    };
    let restore = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_rad"))
            .env("RAD_HOME", alice.home.path())
            .args([
                "cob",
                "restore",
                "--repo",
                &rid.to_string(),
                "--user",
                &user.to_string(),
            ])
            .output()
            .unwrap()
    };
    let target = |name: &git::fmt::Namespaced| {
        repo.backend
            .find_reference(name)
            .ok()
            .and_then(|r| r.target())
    };

    sign(&[(&issue, first), (&patch, latest)]);
    sign(&[(&issue, latest)]);
    sign(&[]);
    alice.policies.seed(&rid, Scope::Followed).unwrap();
    let result = restore();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains(&format!("rad follow {user}")));
    assert_eq!(target(&issue), None);
    assert_eq!(target(&patch), None);

    alice.policies.follow(&bob.id, None).unwrap();
    let result = restore();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(target(&issue), Some(latest.into()));
    assert_eq!(target(&patch), Some(latest.into()));
    assert!(
        repo.backend
            .find_reference(&git::refs::storage::IDENTITY_ROOT.with_namespace((&bob.id).into()))
            .is_err()
    );

    let missing = "1111111111111111111111111111111111111111".parse().unwrap();
    sign(&[(&issue, missing), (&patch, first)]);
    assert!(restore().status.success());
    assert_eq!(target(&patch), Some(latest.into()));

    for name in [&issue, &patch] {
        repo.backend.find_reference(name).unwrap().delete().unwrap();
    }
    let result = restore();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains(&missing.to_string()));
    assert_eq!(target(&issue), None);
    assert_eq!(target(&patch), Some(first.into()));
}
