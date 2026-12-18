use crate::util::environment::Environment;
use radicle::node::DEFAULT_TIMEOUT;
use radicle::node::Event;
use radicle::node::policy::Scope;
use radicle::node::{Alias, Handle as _};
use radicle::prelude::RepoId;
use radicle::storage::ReadStorage as _;
use std::str::FromStr;
use std::time;

#[test]
fn rad_id() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.handle.seed(acme, Scope::All).unwrap();
    alice.connect(&bob).converge([&bob]);

    let events = alice.handle.events();
    bob.fork(acme, bob.home.path()).unwrap();
    bob.announce(acme, 2, bob.home.path()).unwrap();
    alice.has_remote_of(&acme, &bob.id);

    // Alice must have Bob to try add them as a delegate
    events
        .wait(
            |e| matches!(e, Event::RefsFetched { .. }).then_some(()),
            time::Duration::from_secs(6),
        )
        .unwrap();

    environment.test("rad-id", &alice).unwrap();
}

#[test]
fn rad_id_repair_invalid_project_name() {
    use radicle::identity::Identity;
    use radicle::identity::doc::GetPayload as _;
    use radicle::storage::{ReadRepository as _, WriteRepository as _};
    use radicle::test::fixtures;

    let mut environment = Environment::new();
    let mut alice = environment.node("alice");
    let bob = environment.node("bob");
    let rid = alice.project("acme", "");
    let alice = alice.spawn();
    let mut bob = bob.spawn();
    bob.connect(&alice);
    bob.handle.seed(rid, Scope::All).unwrap();
    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap()
        .success()
        .unwrap();

    // Both delegates must sign the repair while the invalid revision is current.
    let repo = alice.storage.repository(rid).unwrap();
    let mut identity = Identity::load_mut(&repo, &alice.signer).unwrap();
    let fixed = identity
        .doc()
        .clone()
        .with_edits(|raw| {
            raw.delegate(bob.id.into());
            raw.threshold = 2;
        })
        .unwrap();
    let invalid = fixtures::propose_invalid_project_name(&mut identity, &alice.signer, &fixed);
    repo.set_identity_head_to(invalid).unwrap();
    assert!(repo.identity_doc().unwrap().project().unwrap().is_err());

    alice
        .rad(
            "id",
            &[
                "update",
                "--repo",
                &rid.to_string(),
                "--title",
                "Fix name",
                "--description",
                "",
                "--payload",
                "xyz.radicle.project",
                "name",
                r#""acme""#,
            ],
            environment.work(&alice),
        )
        .unwrap();
    assert_eq!(repo.identity_head().unwrap(), invalid);

    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap()
        .success()
        .unwrap();
    let other = bob.storage.repository(rid).unwrap();
    assert_eq!(other.identity_head().unwrap(), invalid);
    let identity = Identity::load(&other).unwrap();
    let repair = identity.revisions().find(|r| r.is_active()).unwrap();
    assert_eq!(repair.parent, Some(invalid));
    assert_eq!(repair.doc, fixed);

    bob.rad(
        "id",
        &[
            "accept",
            &repair.id.to_string(),
            "--repo",
            &rid.to_string(),
            "--no-confirm",
        ],
        environment.work(&bob),
    )
    .unwrap();
    assert_eq!(other.identity_head().unwrap(), repair.id);
    assert_eq!(other.identity_doc().unwrap().doc, fixed);
}

#[test]
fn rad_id_threshold() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let seed = environment.node("seed");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut seed = seed.spawn();
    let mut bob = bob.spawn();

    seed.handle.seed(acme, Scope::All).unwrap();
    alice.handle.seed(acme, Scope::Followed).unwrap();
    alice
        .handle
        .follow(seed.id, Some(Alias::new("seed")))
        .unwrap();

    alice.connect(&seed).connect(&bob);
    bob.connect(&seed);
    alice.routes_to(&[(acme, seed.id)]);
    seed.handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    environment.formula("rad-id-threshold").unwrap().assert();
}

#[test]
fn rad_id_threshold_soft_fork() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    let events = bob.handle.events();
    bob.handle.seed(acme, Scope::All).unwrap();
    alice.connect(&bob).converge([&bob]);

    events
        .wait(
            |e| matches!(e, Event::RefsFetched { .. }).then_some(()),
            time::Duration::from_secs(6),
        )
        .unwrap();

    environment
        .formula("rad-id-threshold-soft-fork")
        .unwrap()
        .assert();
}

#[test]
fn rad_id_update_delete_field() {
    Environment::alice(["rad-init", "rad-id-update-delete-field"]);
}

#[test]
fn rad_id_multi_delegate() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let eve = environment.node("eve");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();

    alice.handle.seed(acme, Scope::All).unwrap();
    bob.handle.follow(eve.id, None).unwrap();
    eve.handle.follow(bob.id, None).unwrap();
    alice.connect(&bob).converge([&bob]);
    eve.connect(&alice).converge([&alice]);

    bob.fork(acme, environment.work(&bob)).unwrap();
    bob.has_remote_of(&acme, &alice.id);
    alice.has_remote_of(&acme, &bob.id);

    eve.fork(acme, environment.work(&eve)).unwrap();
    eve.has_remote_of(&acme, &bob.id);
    alice.has_remote_of(&acme, &eve.id);
    alice.is_synced_with(&acme, &eve.id);
    alice.is_synced_with(&acme, &bob.id);

    // TODO: Have formula with two connected nodes and a tracked project.
    environment
        .formula("rad-id-multi-delegate")
        .unwrap()
        .assert();
}

#[test]
fn rad_id_unauthorized_delegate() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    // Alice sets up the seed
    alice.handle.seed(acme, Scope::Followed).unwrap();

    bob.connect(&alice).converge([&alice]);
    bob.rad(
        "clone",
        &[acme.to_string().as_str()],
        environment.work(&bob),
    )
    .unwrap();

    environment
        .formula("rad-id-unauthorized-delegate")
        .unwrap()
        .assert();
}

#[test]
fn rad_id_collaboration() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let eve = environment.node("eve");
    let seed = environment.seed("seed");
    let sam = environment.seed("sam");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();
    let mut seed = seed.spawn();
    let mut sam = sam.spawn();

    // Alice sets up the seed and follows Bob and Eve via the CLI
    alice.handle.seed(acme, Scope::Followed).unwrap();
    alice
        .handle
        .follow(seed.id, Some(Alias::new("seed")))
        .unwrap();

    // The seed is trustful and will fetch from anyone
    seed.handle.seed(acme, Scope::All).unwrap();

    // Sam only follows Alice and Bob
    sam.handle.seed(acme, Scope::Followed).unwrap();
    sam.handle.follow(alice.id, None).unwrap();
    sam.handle.follow(bob.id, None).unwrap();

    let routes = [(acme, seed.id), (acme, sam.id)];
    for node in [&mut alice, &mut bob, &mut eve] {
        node.connect(&seed).connect(&sam).routes_to(&routes);
    }

    seed.handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    sam.handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    environment
        .formula("rad-id-collaboration")
        .unwrap()
        .assert();

    // Ensure the seeds have fetched all nodes.
    let repo = seed.storage.repository(acme).unwrap();
    let mut remotes = repo
        .remote_ids()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut expected = vec![alice.id, bob.id, eve.id];
    remotes.sort();
    expected.sort();
    assert_eq!(remotes, expected);

    let repo = sam.storage.repository(acme).unwrap();
    let mut remotes = repo
        .remote_ids()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut expected = vec![alice.id, bob.id, eve.id];
    remotes.sort();
    expected.sort();
    assert_eq!(remotes, expected);
}

#[test]
fn rad_id_conflict() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();

    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob).converge([&bob]);

    bob.fork(acme, environment.work(&bob)).unwrap();
    bob.announce(acme, 2, bob.home.path()).unwrap();
    alice.has_remote_of(&acme, &bob.id);

    environment.formula("rad-id-conflict").unwrap().assert();
}

#[test]
fn rad_id_unknown_field() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");

    environment.repository(&alice);
    environment.test("rad-init", &alice).unwrap();

    let alice = alice.spawn();
    environment.test("rad-id-unknown-field", &alice).unwrap();
}

#[test]
fn rad_id_private() {
    Environment::alice(["rad-init-private", "rad-id-private"]);
}
