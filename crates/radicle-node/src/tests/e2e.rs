use std::{collections::HashSet, thread, time};

use radicle::cob;
use radicle::cob::Title;
use radicle::cob::store::access::{ReadOnly, WriteAs};
use radicle::crypto::{Signer as _, SigningKey};
use radicle::git::fmt::Component;
use radicle::identity::doc::GetPayload as _;
use test_log::test;

use radicle::git::raw::ErrorExt as _;
use radicle::node::Event;
use radicle::node::policy::Scope;
use radicle::node::{Alias, ConnectResult, DEFAULT_TIMEOUT, FetchResult, Handle as _};
use radicle::storage::{
    ReadRepository, ReadStorage, RefUpdate, RemoteRepository, SignRepository, ValidateRepository,
    WriteRepository, WriteStorage,
};
use radicle::test::fixtures;
use radicle::{assert_matches, rad};
use radicle::{git, issue};

use crate::test::node::{Node, NodeHandle, converge};
use protocol::service;
use radicle::node::config::Limits;
use radicle::node::{Config, ConnectOptions};
use radicle::storage::git::transport;

mod config {
    use super::*;
    use radicle::node::config::{Config, Relay};

    /// Relay node config.
    pub fn relay(alias: &'static str) -> Config {
        Config {
            relay: Relay::Always,
            ..Config::test(Alias::new(alias))
        }
    }

    /// Get the scale or "test size". This is used to scale tests with more
    /// data. Defaults to `1`.
    pub fn scale() -> usize {
        std::env::var("RAD_TEST_SCALE")
            .map(|s| {
                s.parse()
                    .expect("repository: invalid value for `RAD_TEST_SCALE`")
            })
            .unwrap_or(1)
    }
}

#[test]
fn startup_rejects_excess_inbound_reservations() {
    use crate::runtime::{Error, Runtime};

    let tmp = tempfile::tempdir().unwrap();
    let mut config = config::relay("alice");
    config.limits.connection.inbound = 0.into();
    config.reserved.insert(*SigningKey::mock(37).public_key());
    let alice = Node::init(tmp.path(), config, 13);
    let socket = alice.home.socket_default();
    let (_, signals) = std::sync::mpsc::channel();
    let result = Runtime::init(
        alice.home,
        alice.config,
        socket.clone(),
        vec![],
        signals,
        alice.secret_key,
    );
    assert_matches!(
        result.err(),
        Some(Error::Service(err)) if matches!(*err, service::Error::TooManyReservedNodes { reserved: 1, limit: 0 })
    );
    assert!(!socket.exists());
}

#[test]
fn loopback_bypasses_inbound_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = config::relay("alice");
    config.limits.connection.inbound = 0.into();
    let alice = Node::init(tmp.path(), config, 13).spawn();
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37).spawn();

    bob.connect(&alice);
    assert!(
        alice
            .handle
            .sessions()
            .unwrap()
            .iter()
            .any(|s| s.nid == bob.id)
    );
}

#[test]
fn startup_initializes_missing_cob_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    std::fs::remove_file(alice.home.cobs().join(cob::cache::COBS_DB_FILE)).unwrap();

    let alice = alice.spawn();
    alice.home.cobs_db().unwrap().check_version().unwrap();
}

#[test]
fn startup_leaves_outdated_cob_cache_untouched() {
    // Even an empty file already exists and requires explicit migration.
    assert_startup_rejects_cob_cache(0);
    assert_startup_rejects_cob_cache(3);
}

fn assert_startup_rejects_cob_cache(version: usize) {
    use crate::runtime::{Error, Runtime};

    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let home = alice.home;
    std::fs::remove_file(home.cobs().join(cob::cache::COBS_DB_FILE)).unwrap();
    home.cobs_db_mut()
        .unwrap()
        .migrate_to(version, &alice.storage, cob::migrate::ignore)
        .unwrap();

    let socket = home.socket_default();
    let (_, signals) = std::sync::mpsc::channel();
    let result = Runtime::init(
        home.clone(),
        alice.config,
        socket.clone(),
        vec![],
        signals,
        alice.secret_key,
    );
    assert_matches!(
        result.err(),
        Some(Error::CobsCache(cob::cache::Error::OutOfDate))
    );
    assert_eq!(home.cobs_db().unwrap().version().unwrap(), version);
    assert!(!socket.exists());
}

#[test]
//
//     alice -- bob
//
fn inventory_sync_basic() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);

    alice.project("alice", "");
    bob.project("bob", "");

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);

    let routes = converge([&alice, &bob]);
    assert_eq!(routes.len(), 2);
}

#[test]
//
//     alice -- bob -- eve
//
fn inventory_sync_bridge() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let mut eve = Node::init(tmp.path(), config::relay("eve"), 42);

    alice.project("alice", "");
    bob.project("bob", "");
    eve.project("eve", "");

    let mut alice = alice.spawn();
    let mut eve = eve.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);
    eve.connect(&bob);

    let routes = converge([&alice, &bob, &eve]);
    assert_eq!(routes.len(), 3);
}

#[test]
//
//     alice -- bob
//       |       |
//     carol -- eve
//
fn inventory_sync_ring() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let mut eve = Node::init(tmp.path(), config::relay("eve"), 42);
    let mut carol = Node::init(tmp.path(), Config::test(Alias::new("carol")), 73);

    alice.project("alice", "");
    bob.project("bob", "");
    eve.project("eve", "");
    carol.project("carol", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();
    let mut carol = carol.spawn();

    alice.connect(&bob);
    bob.connect(&eve);
    eve.connect(&carol);
    carol.connect(&alice);

    let routes = converge([&alice, &bob, &eve, &carol]);
    assert_eq!(routes.len(), 4);
}

#[test]
//
//             dave
//              |
//     eve -- alice -- bob
//              |
//            carol
//
fn inventory_sync_star() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let mut eve = Node::init(tmp.path(), config::relay("eve"), 42);
    let mut carol = Node::init(tmp.path(), Config::test(Alias::new("carol")), 73);
    let mut dave = Node::init(tmp.path(), Config::test(Alias::new("dave")), 91);

    alice.project("alice", "");
    bob.project("bob", "");
    eve.project("eve", "");
    carol.project("carol", "");
    dave.project("dave", "");

    let alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();
    let mut carol = carol.spawn();
    let mut dave = dave.spawn();

    bob.connect(&alice);
    eve.connect(&alice);
    carol.connect(&alice);
    dave.connect(&alice);

    let routes = converge([&alice, &bob, &eve, &carol, &dave]);
    assert_eq!(routes.len(), 5);
}

#[test]
fn public_to_private_to_public_replay() {
    use radicle::identity::Identity;
    use radicle::identity::Visibility;

    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = SigningKey::mock(99);

    assert!(alice.id.to_human() > bob.public_key().to_human());

    let rid = alice.project("acme", "");
    let repo = alice.storage.repository(rid).unwrap();
    let public_root = repo.identity_root().unwrap();

    assert_eq!(
        Identity::load(&repo).unwrap().doc().visibility(),
        &Visibility::Public
    );

    let mut identity = Identity::load_mut(&repo, &alice.secret_key).unwrap();
    let private_doc = repo
        .identity_doc()
        .unwrap()
        .doc
        .with_edits(|doc| {
            doc.visibility = Visibility::private([]);
        })
        .unwrap();
    let private_rev = identity
        .update(Title::new("Private").unwrap(), "", &private_doc)
        .unwrap();
    repo.set_identity_head_to(private_rev).unwrap();

    assert_eq!(
        Identity::load(&repo).unwrap().doc().visibility(),
        &Visibility::private([])
    );

    let remote = *bob.public_key();
    let id_ref = format!("refs/namespaces/{}/refs/rad/id", remote);
    let root_ref = format!("refs/namespaces/{}/refs/rad/root", remote);

    let public_commit = repo.raw().find_commit(public_root.into()).unwrap();

    let tree = public_commit.tree().unwrap();
    // The tree signature is the last `gpgsig` block: the one an attacker can
    // reuse on a new commit around the same tree.
    let signature = radicle::test::cob::extract_tree_signature(&public_commit);

    let time = git::raw::Time::new(1700000000, 0);
    let author = git::raw::Signature::new("Bob", "bob@example.invalid", &time).unwrap();
    let wrapper_buffer = repo
        .raw()
        .commit_create_buffer(
            &author.clone(),
            &author,
            "Rewrapped historical identity root",
            &tree,
            &[],
        )
        .unwrap();
    let wrapper_content = std::str::from_utf8(&wrapper_buffer).unwrap();
    let wrapper = repo
        .raw()
        .commit_signed(wrapper_content, &signature, None)
        .unwrap();
    let cob_ref = format!(
        "refs/namespaces/{}/refs/cobs/{}/{}",
        remote,
        *radicle::cob::identity::TYPENAME,
        wrapper
    );

    repo.raw().reference(&cob_ref, wrapper, true, "").unwrap();

    repo.raw().reference(&id_ref, wrapper, true, "").unwrap();

    repo.raw().reference(&root_ref, wrapper, true, "").unwrap();

    repo.sign_refs(&bob).unwrap();

    // Recompute and set the identity head, just like `rad id cache` would do.
    repo.set_identity_head().unwrap();

    assert_eq!(
        Identity::load(&repo).unwrap().doc().visibility(),
        &Visibility::private([])
    );
}

#[test]
fn replication() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = bob.project("acme", "");

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    let inventory = alice.storage.repositories().unwrap().infos;
    assert!(inventory.is_empty());

    let updated = alice.handle.seed(acme, Scope::All).unwrap();
    assert!(updated);

    let seeds = alice.handle.seeds_for(acme, None).unwrap();
    assert!(seeds.is_connected(&bob.id));

    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    let updated = match result {
        FetchResult::Success { updated, .. } => updated,
        FetchResult::Failed { reason } => {
            panic!("Fetch failed from {}: {reason}", bob.id);
        }
    };
    assert!(!updated.is_empty());

    log::debug!(target: "test", "Fetch complete with {}", bob.id);

    let inventory = alice.storage.repositories().unwrap().infos;
    let alice_repo = alice.storage.repository(acme).unwrap();
    let bob_repo = bob.storage.repository(acme).unwrap();

    let alice_refs = alice_repo
        .references()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let bob_refs = bob_repo
        .references()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();

    assert_eq!(inventory.first().map(|r| r.rid), Some(acme));
    assert_eq!(alice_refs, bob_refs);
    assert_matches!(
        alice.storage.repository(acme).unwrap().validate(),
        Ok(validations) if validations.is_empty()
    );

    // Ensure that .keep files are deleted upon replication
    {
        let repo = alice.storage.repository(acme).unwrap();
        let pack_dir = repo.path().join("objects").join("pack");
        for entry in std::fs::read_dir(pack_dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            assert_ne!(
                path.extension(),
                Some("keep".as_ref()),
                "found .keep file after fetch: {path:?}"
            );
        }
    }
}

#[test]
fn replication_ref_in_sigrefs() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let acme = bob.project("acme", "");
    // Delete one of the signed refs.
    bob.storage
        .repository_mut(acme)
        .unwrap()
        .reference(&bob.id, &git::fmt::qualified!("refs/heads/master"))
        .unwrap()
        .delete()
        .unwrap();

    let mut alice = alice.spawn();

    // At this point, bob will migrate sigrefs, because there only is a
    // root commit in his `refs/heads/sigrefs`.
    let bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    alice.handle.seed(acme, Scope::All).unwrap();
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    assert_matches!(result, FetchResult::Success { .. });

    // Before automatic migration of sigrefs was introduced,
    // alice would still see bob's master branch at this point and we
    // would assert `.is_ok()`.
    // With automatic migration, refs are signed as bob's node starts
    // up, which is after he removes his ref locally, thus we now
    // assert `.is_err()`.
    assert!(
        alice
            .storage
            .repository(acme)
            .unwrap()
            .reference(&bob.id, &git::fmt::qualified!("refs/heads/master"))
            .is_err(),
        "refs/namespaces/{}/refs/heads/master does not exist",
        bob.id
    );
}

#[test]
fn replication_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let carol = SigningKey::mock(8);
    let acme = bob.project("acme", "");
    let repo = bob.storage.repository_mut(acme).unwrap();
    let (_, head) = repo.head().unwrap();
    let id = repo.identity_head().unwrap();

    // Create some unsigned refs for Carol in Bob's storage.
    repo.raw()
        .reference(
            &git::fmt::qualified!("refs/heads/carol")
                .with_namespace(Component::from(carol.public_key())),
            head.into(),
            true,
            &String::default(),
        )
        .unwrap();
    repo.raw()
        .reference(
            &git::refs::storage::id(carol.public_key()),
            id.into(),
            true,
            &String::default(),
        )
        .unwrap();

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    alice.handle.follow(*carol.public_key(), None).unwrap();
    alice.handle.seed(acme, Scope::Followed).unwrap();
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    // Fetch is successful despite not fetching Carol's refs, since she isn't a delegate.
    assert!(result.is_success());

    let repo = alice.storage.repository(acme).unwrap();
    let mut remotes = repo.remote_ids().unwrap();

    assert_eq!(remotes.next().unwrap().unwrap(), bob.id);
    assert!(remotes.next().is_none());

    assert!(repo.validate().unwrap().is_empty());
}

#[test]
fn migrated_clone() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    let updated = bob.handle.seed(acme, Scope::All).unwrap();
    assert!(updated);

    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    log::debug!(target: "test", "Fetch complete with {}", alice.id);

    // Simulate alice deleting the project and cloning it again
    {
        let path = alice.storage.path().join(acme.canonical());
        std::fs::remove_dir_all(path).unwrap();
    }
    assert!(!alice.storage.contains(&acme).unwrap());
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    let alice_repo = alice.storage.repository(acme).unwrap();
    let bob_repo = bob.storage.repository(acme).unwrap();

    let alice_refs = alice_repo
        .references()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let bob_refs = bob_repo
        .references()
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();

    assert_eq!(alice_refs, bob_refs);
    assert_matches!(
        alice.storage.repository(acme).unwrap().validate(),
        Ok(validations) if validations.is_empty()
    );
}

#[test]
fn dont_fetch_owned_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    assert!(bob.handle.seed(acme, Scope::Followed).unwrap());

    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    log::debug!(target: "test", "Fetch complete with {}", bob.id);

    alice.issue(acme, Title::new("Don't fetch self").unwrap(), "Use ^");
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success())
}

#[test]
fn fetch_followed_remotes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = alice.project("acme", "");
    let mut signers = Vec::with_capacity(5);
    {
        for i in 0..5 {
            let signer = SigningKey::mock(i);
            rad::fork_remote(acme, &alice.id, &signer, &alice.storage).unwrap();
            signers.push(signer);
        }
    }

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    let followed = signers
        .iter()
        .map(|s| *s.public_key())
        .take(2)
        .collect::<HashSet<_>>();

    assert!(
        followed.len() < signers.len(),
        "Bob is only trusting a subset of peers"
    );
    assert!(bob.handle.seed(acme, Scope::Followed).unwrap());
    for nid in &followed {
        assert!(bob.handle.follow(*nid, None).unwrap());
    }

    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    log::debug!(target: "test", "Fetch complete with {}", bob.id);

    let bob_repo = bob.storage.repository(acme).unwrap();
    let bob_remotes = bob_repo
        .remote_ids()
        .unwrap()
        .collect::<Result<HashSet<_>, _>>()
        .unwrap();

    assert_eq!(bob_remotes.len(), followed.len() + 1);
    assert!(bob_remotes.is_superset(&followed));
    assert!(bob_remotes.contains(&alice.id));
}

#[test]
fn missing_remote() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let carol = SigningKey::mock(98);

    alice.connect(&bob);
    converge([&alice, &bob]);

    assert!(bob.handle.seed(acme, Scope::Followed).unwrap());
    assert!(bob.handle.follow(*carol.public_key(), None).unwrap());
    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());
    log::debug!(target: "test", "Fetch complete with {}", bob.id);

    rad::fork_remote(acme, &alice.id, &carol, &bob.storage).unwrap();

    alice.issue(
        acme,
        Title::new("Missing Remote").unwrap(),
        "Fixing the missing remote issue",
    );
    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());
    log::debug!(target: "test", "Fetch complete with {}", bob.id);
}

#[test]
fn fetch_preserves_only_required_cob_refs() {
    use radicle::test::cob::{as_tree_only, publish};

    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let rid = alice.project("acme", "");
    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let issue = alice.issue(rid, Title::new("Bug").unwrap(), "Details");
    let draft = alice.issue(rid, Title::new("Draft").unwrap(), "Details");
    let source = alice.storage.repository(rid).unwrap();
    let carol = SigningKey::mock(98);
    let mut issues = issue::Cache::no_cache(&source, &carol).unwrap();
    let other = *issues
        .create(Title::new("Other").unwrap(), "Details", &[], &[], [])
        .unwrap()
        .id();
    let comment = |signer: &SigningKey, id| {
        let mut issues = issue::Cache::no_cache(&source, signer).unwrap();
        let mut issue = issues.get_mut(id).unwrap();
        let root = *issue.root().0;
        issue.comment("Reply", root, vec![]).unwrap();
    };
    let name = |id| {
        git::refs::storage::cob_with_namespace(&alice.id, &issue::TYPENAME, id).strip_namespace()
    };
    // Alice's tree-only replies require her public refs.
    for id in [&issue, &draft, &other] {
        comment(&alice.signer, id);
        let tip = source.reference_oid(&alice.id, &name(id)).unwrap();
        let legacy = as_tree_only(&source, &alice.signer, tip);
        publish(&source, &alice.signer, &issue::TYPENAME, id, legacy);
    }
    source.sign_refs(&alice.signer).unwrap();
    let cob = name(&issue);
    let unused = name(&other);
    let drafted = name(&draft);
    // Eve depends on Alice's reply to the other issue. Carol only has the root.
    let eve = SigningKey::mock(99);
    comment(&eve, &other);
    let branch = git::fmt::qualified!("refs/heads/topic");
    alice.commit_to(rid, &branch);

    bob.connect(&alice);
    converge([&alice, &bob]);
    bob.handle.seed(rid, Scope::All).unwrap();
    let mut fetch = || {
        bob.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .success()
            .unwrap();
    };
    fetch();
    let repo = bob.storage.repository(rid).unwrap();
    let tip = repo.reference_oid(&alice.id, &cob).unwrap();
    assert!(repo.reference_oid(&alice.id, &unused).is_ok());
    assert!(repo.reference_oid(eve.public_key(), &unused).is_ok());
    assert!(repo.reference_oid(&alice.id, &branch).is_ok());

    // Only Bob's COB ref needs this tip.
    let draft_tip = repo.reference_oid(&alice.id, &drafted).unwrap();
    let drafts = radicle::storage::git::cob::DraftStore::new(&repo, bob.id);
    cob::object::Storage::update(&drafts, &bob.id, &issue::TYPENAME, &draft, &draft_tip).unwrap();

    // Eve deletes her tip and Carol replies to the first issue in the
    // same fetch as Alice's deletions. Only the surviving tips count.
    source
        .reference(eve.public_key(), &unused)
        .unwrap()
        .delete()
        .unwrap();
    source.sign_refs(&eve).unwrap();
    comment(&carol, &issue);
    for name in [&cob, &unused, &drafted, &branch] {
        source.reference(&alice.id, name).unwrap().delete().unwrap();
    }
    source.sign_refs(&alice.signer).unwrap();

    fetch();
    assert!(repo.reference_oid(carol.public_key(), &cob).is_ok());
    assert_eq!(repo.reference_oid(&alice.id, &cob).unwrap(), tip);
    assert_eq!(repo.reference_oid(&alice.id, &drafted).unwrap(), draft_tip);
    assert_eq!(
        repo.reference_oid(carol.public_key(), &unused).unwrap(),
        *other
    );
    assert!(matches!(repo.reference_oid(eve.public_key(), &unused), Err(e) if e.is_not_found()));
    assert!(matches!(repo.reference_oid(&alice.id, &unused), Err(e) if e.is_not_found()));
    assert!(matches!(repo.reference_oid(&alice.id, &branch), Err(e) if e.is_not_found()));

    // Once both COB refs are up for deletion, neither protects the other.
    source
        .reference(carol.public_key(), &cob)
        .unwrap()
        .delete()
        .unwrap();
    source.sign_refs(&carol).unwrap();
    fetch();
    for author in [&alice.id, carol.public_key()] {
        assert!(matches!(repo.reference_oid(author, &cob), Err(e) if e.is_not_found()));
    }
}

#[test]
fn fetch_rejects_non_forward_cob_updates() {
    use cob::change::{Storage as _, Template};

    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = SigningKey::mock(37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);
    let rid = alice.project("acme", "");
    let mut alice = alice.spawn();
    let mut eve = eve.spawn();
    let id = alice.issue(rid, Title::new("Bug").unwrap(), "Details");
    let source = alice.storage.repository(rid).unwrap();
    let mut issues = issue::Cache::no_cache(&source, &bob).unwrap();
    let comment = issues
        .get_mut(&id)
        .unwrap()
        .comment("Reply", *id, vec![])
        .unwrap();
    let closed = issue::State::Closed {
        reason: issue::CloseReason::Solved,
    };
    let mut issues = issue::Cache::no_cache(&source, &alice.signer).unwrap();
    issues.get_mut(&id).unwrap().lifecycle(closed).unwrap();

    eve.connect(&alice);
    eve.handle.seed(rid, Scope::All).unwrap();
    let mut fetch = || {
        eve.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .success()
            .unwrap()
            .1
    };
    fetch();
    let repo = eve.storage.repository(rid).unwrap();
    let name = git::refs::storage::cob_with_namespace(bob.public_key(), &issue::TYPENAME, &id)
        .strip_namespace();
    let before = repo.remote(bob.public_key()).unwrap().refs;
    let publish = |tip| {
        cob::object::Storage::update(&source, bob.public_key(), &issue::TYPENAME, &id, &tip)
            .unwrap();
        source.sign_refs(&bob).unwrap()
    };

    // A related Git parent does not establish COB ancestry.
    let entry = source.load(comment).unwrap();
    let sibling = source
        .store(
            entry.resource,
            vec![comment],
            &bob,
            Template {
                type_name: issue::TYPENAME.clone(),
                version: entry.manifest.version,
                tips: vec![*id],
                message: "Another reply".into(),
                embeds: vec![],
                contents: entry.contents,
            },
        )
        .unwrap();
    assert!(source.is_ancestor_of(comment, sibling.id).unwrap());
    let branch = git::fmt::qualified!("refs/heads/topic");
    for tip in [*id, sibling.id] {
        alice.commit_to(rid, &branch);
        assert_ne!(publish(tip).at, before.at);
        let remotes = fetch();
        assert!(!remotes.contains(bob.public_key()));
        assert!(remotes.contains(&alice.id));
        assert_eq!(
            repo.reference_oid(&alice.id, &branch).unwrap(),
            source.reference_oid(&alice.id, &branch).unwrap()
        );
        assert_eq!(repo.remote(bob.public_key()).unwrap().refs, before);
        assert_eq!(
            repo.reference_oid(bob.public_key(), &name).unwrap(),
            comment
        );
        let issues = issue::Issues::open(&repo, ReadOnly).unwrap();
        assert_eq!(*issues.get(&id).unwrap().unwrap().state(), closed);
    }

    // Resume from the original history. Alice's close connects Bob's
    // next comment to his previous tip transitively.
    publish(comment);
    let mut issues = issue::Cache::no_cache(&source, &bob).unwrap();
    let next = issues
        .get_mut(&id)
        .unwrap()
        .comment("Follow-up", *id, vec![])
        .unwrap();
    assert!(fetch().contains(bob.public_key()));
    assert_eq!(repo.reference_oid(bob.public_key(), &name).unwrap(), next);
}

#[test]
fn fetch_preserve_owned_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = alice.project("acme", "");
    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    assert!(bob.handle.seed(acme, Scope::Followed).unwrap());
    assert!(bob.handle.follow(alice.id, None).unwrap());

    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    log::debug!(target: "test", "Fetch complete with {}", bob.id);

    alice.issue(acme, Title::new("Bug").unwrap(), "Bugs, bugs, bugs");

    let before = alice
        .storage
        .repository(acme)
        .unwrap()
        .references_of(&alice.id)
        .unwrap();

    // Fetch shouldn't prune any of our own refs.
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    let (updated, _) = result.success().unwrap();
    assert_eq!(updated, vec![]);

    let after = alice
        .storage
        .repository(acme)
        .unwrap()
        .references_of(&alice.id)
        .unwrap();

    assert_eq!(before, after);
}

#[test]
fn clone() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = bob.project("acme", "");

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    transport::local::register(alice.storage.clone());

    let _ = alice.handle.seed(acme, Scope::All).unwrap();
    let seeds = alice.handle.seeds_for(acme, None).unwrap();
    assert!(seeds.is_connected(&bob.id));

    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    rad::fork(acme, &alice.signer, &alice.storage).unwrap();

    let working = rad::checkout(
        acme,
        alice.signer.public_key(),
        tmp.path().join("clone"),
        &alice.storage,
        false,
    )
    .unwrap();

    // Makes test finish faster.
    drop(alice);

    let head = working.head().unwrap();
    let oid = head.target().unwrap();

    let (_, canonical) = bob
        .storage
        .repository(acme)
        .unwrap()
        .canonical_head()
        .unwrap();

    assert_eq!(canonical, oid);

    // Make sure that bob has refs/rad/id set
    assert!(
        bob.storage
            .repository(acme)
            .unwrap()
            .identity_head()
            .is_ok()
    );
}

#[test]
fn clone_without_founder_namespace() {
    use radicle::identity::Identity;

    let tmp = tempfile::tempdir().unwrap();
    let mut amy = Node::init(tmp.path(), config::relay("amy"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);
    let rid = amy.project("acme", "");

    // Amy hands over the repository to Bob, making him the sole delegate.
    let doc = {
        let repo = amy.storage.repository(rid).unwrap();
        let mut identity = Identity::load_mut(&repo, &amy.secret_key).unwrap();
        let doc = identity
            .doc()
            .clone()
            .with_edits(|doc| {
                doc.delegate(bob.id.into());
                assert!(doc.rescind(&amy.id.into()).unwrap());
            })
            .unwrap();
        assert_eq!(doc.delegates().len(), 1);
        let revision = identity
            .update(Title::new("Hand over to Bob").unwrap(), "", &doc)
            .unwrap();
        repo.set_identity_head_to(revision).unwrap();

        doc
    };

    let amy = amy.spawn();
    let mut bob = bob.spawn();
    bob.connect(&amy);
    bob.handle.seed(rid, Scope::All).unwrap();

    assert_matches!(
        bob.handle
            .fetch(rid, amy.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );

    // Have Bob fork Amy's namespace, so that the default branch remains
    // well defined.
    rad::fork_remote(rid, &amy.id, &bob.signer, &bob.storage).unwrap();

    bob.disconnect(&amy);

    let founder = amy.id;
    drop(amy);

    let repo = bob.storage.repository(rid).unwrap();
    let identity = Identity::load(&repo).unwrap();

    assert!(!identity.doc().is_delegate(&founder.into()));
    assert_eq!(identity.doc().delegates().len(), 1);
    assert!(identity.doc().is_delegate(&bob.id.into()));

    // Bob still has the founder's namespace.
    assert!(
        repo.reference_oid(&founder, &git::refs::storage::IDENTITY_ROOT)
            .is_ok()
    );

    // Eve has no cached refs/rad/id. Fetching with followed scope must also
    // include the founder, Amy, even though she is no longer a delegate.
    let mut eve = eve.spawn();
    eve.connect(&bob);

    assert!(!eve.storage.contains(&rid).unwrap());
    eve.handle.seed(rid, Scope::Followed).unwrap();

    assert!(
        eve.handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );

    let cloned = eve.storage.repository(rid).unwrap();
    assert_eq!(cloned.identity_doc().unwrap().doc, doc);
}

mod historical_delegates {
    use super::*;
    use radicle::identity::{Identity, RepoId};
    use radicle::test::cob::{as_tree_only, publish};
    use test_log::test;

    enum Removal {
        LegacyProposal,
        DecidingVote,
    }

    // Alice adds Bob, then they agree to remove him. Both signatures
    // are needed to adopt the removal, independent of the branch threshold.
    fn project(
        alice: &mut Node,
        bob: &SigningKey,
        removal: Removal,
    ) -> (RepoId, git::Oid, git::Oid) {
        let (rid, added) = add_bob(alice, bob);
        let repo = alice.storage.repository(rid).unwrap();
        let removed = remove_bob(&repo, &alice.secret_key, bob, removal);
        (rid, added, removed)
    }

    fn add_bob(alice: &mut Node, bob: &SigningKey) -> (RepoId, git::Oid) {
        let rid = alice.project("acme", "");
        let repo = alice.storage.repository(rid).unwrap();
        (rid, add_bob_to(&repo, &alice.secret_key, bob))
    }

    fn add_bob_to(
        repo: &radicle::storage::git::Repository,
        alice: &SigningKey,
        bob: &SigningKey,
    ) -> git::Oid {
        let mut identity = Identity::load_mut(repo, alice).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.delegate(bob.public_key().into());
        let added = identity
            .update(Title::new("Add Bob").unwrap(), "", &doc.verified().unwrap())
            .unwrap();
        assert_eq!(repo.set_identity_head().unwrap(), added);

        repo.sign_refs(alice).unwrap();
        added
    }

    fn remove_bob(
        repo: &radicle::storage::git::Repository,
        alice: &SigningKey,
        bob: &SigningKey,
        removal: Removal,
    ) -> git::Oid {
        let mut identity = Identity::load_mut(repo, alice).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.rescind(&bob.public_key().into()).unwrap();
        let doc = doc.verified().unwrap();
        let title = Title::new("Remove Bob").unwrap();
        let removed = match removal {
            Removal::LegacyProposal => {
                // Alice's tip includes Bob's proposal, but his namespace
                // is required to establish reachability.
                let mut proposer = Identity::load_mut(repo, bob).unwrap();
                let proposal = proposer.update(title, "", &doc).unwrap();
                let legacy = as_tree_only(repo, bob, proposal);
                let root = repo.identity_root().unwrap().into();
                publish(repo, bob, &cob::identity::TYPENAME, &root, legacy);
                let mut voter = Identity::load_mut(repo, alice).unwrap();
                voter.accept(&legacy).unwrap();
                legacy
            }
            Removal::DecidingVote => {
                // Only Bob's tip contains the acceptance.
                let proposal = identity.update(title, "", &doc).unwrap();
                let mut voter = Identity::load_mut(repo, bob).unwrap();
                voter.accept(&proposal).unwrap();
                proposal
            }
        };
        assert_eq!(repo.set_identity_head().unwrap(), removed);
        repo.sign_refs(alice).unwrap();
        repo.sign_refs(bob).unwrap();
        removed
    }

    fn clone_from(alice: &NodeHandle, eve: Node, rid: RepoId) -> NodeHandle {
        let mut eve = eve.spawn();
        eve.connect(alice);
        eve.handle.seed(rid, Scope::Followed).unwrap();
        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert!(result.is_success(), "{result:?}");
        eve
    }

    #[test]
    fn clone_with_former_delegate() {
        for removal in [Removal::LegacyProposal, Removal::DecidingVote] {
            let tmp = tempfile::tempdir().unwrap();
            let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
            let bob = SigningKey::mock(37);
            let eve = Node::init(tmp.path(), config::relay("eve"), 42);
            let (rid, _, removed) = project(&mut alice, &bob, removal);

            let eve = clone_from(&alice.spawn(), eve, rid);
            let repo = eve.storage.repository(rid).unwrap();
            assert!(repo.remote(bob.public_key()).is_ok());
            assert_eq!(repo.identity_head().unwrap(), removed);
            assert_eq!(repo.identity_doc().unwrap().delegates().len(), 1);
            assert!(repo.head().is_ok());
        }
    }

    fn vote_on_pending_branch(
        repo: &radicle::storage::git::Repository,
        alice: &SigningKey,
        bob: &SigningKey,
        carol: &SigningKey,
    ) -> (git::Oid, git::Oid) {
        // Carol can vote on a child of the pending proposal to add her.
        let mut identity = Identity::load_mut(repo, alice).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.delegate(carol.public_key().into());
        let proposal = identity
            .update(
                Title::new("Add Carol").unwrap(),
                "",
                &doc.clone().verified().unwrap(),
            )
            .unwrap();
        doc.rescind(&bob.public_key().into()).unwrap();
        let child = identity
            .transaction("Remove Bob", |tx, repo| {
                *tx = cob::store::Transaction::new_revision(
                    Title::new("Remove Bob").unwrap(),
                    "",
                    &doc.verified().unwrap(),
                    Some(proposal),
                    repo,
                    alice,
                )?;
                Ok(())
            })
            .unwrap();
        let vote = Identity::load_mut(repo, carol)
            .unwrap()
            .accept(&child)
            .unwrap();
        (proposal, vote)
    }

    #[test]
    fn clone_with_vote_on_rejected_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let carol = SigningKey::mock(38);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, added) = add_bob(&mut alice, &bob);
        let repo = alice.storage.repository(rid).unwrap();

        let (proposal, vote) = vote_on_pending_branch(&repo, &alice.secret_key, &bob, &carol);
        repo.sign_refs(&carol).unwrap();

        // Bob rejects the branch. Carol's vote is still a COB ancestor
        // of the new proposal based on the last accepted revision.
        let mut identity = Identity::load_mut(&repo, &bob).unwrap();
        identity.reject(proposal).unwrap();
        assert_eq!(identity.current, added);
        let removed = remove_bob(&repo, &alice.secret_key, &bob, Removal::DecidingVote);

        let eve = clone_from(&alice.spawn(), eve, rid);
        let repo = eve.storage.repository(rid).unwrap();
        let name = git::refs::storage::cob_with_namespace(
            carol.public_key(),
            &radicle::identity::TYPENAME,
            &repo.identity_root().unwrap().into(),
        );
        assert_eq!(
            repo.reference_oid(carol.public_key(), &name.strip_namespace())
                .unwrap(),
            vote
        );
        assert_eq!(repo.identity_head().unwrap(), removed);
    }

    #[test]
    fn clean_preserves_ancestors_of_deciding_vote() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let carol = SigningKey::mock(38);
        let eve = SigningKey::mock(42);
        let (rid, _) = add_bob(&mut alice, &bob);
        let repo = alice.storage.repository(rid).unwrap();

        // Bob proposes his own removal before Carol votes on a competing branch.
        let mut identity = Identity::load_mut(&repo, &bob).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.rescind(&bob.public_key().into()).unwrap();
        let removed = identity
            .update(
                Title::new("Remove Bob").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        let (proposal, vote) = vote_on_pending_branch(&repo, &alice.secret_key, &bob, &carol);
        let vote = as_tree_only(&repo, &carol, vote);
        let root = repo.identity_root().unwrap().into();
        publish(&repo, &carol, &cob::identity::TYPENAME, &root, vote);
        repo.sign_refs(&carol).unwrap();

        // Carol's vote precedes the deciding vote but is absent from rad/id.
        Identity::load_mut(&repo, &bob)
            .unwrap()
            .reject(proposal)
            .unwrap();
        let deciding = Identity::load_mut(&repo, &alice.secret_key)
            .unwrap()
            .accept(&removed)
            .unwrap();
        assert_eq!(repo.set_identity_head().unwrap(), removed);
        assert!(!repo.is_ancestor_of(vote, removed).unwrap());
        assert!(repo.is_ancestor_of(vote, deciding).unwrap());

        // Eve has a fork but no identity COB ref of her own.
        rad::fork(rid, &eve, &alice.storage).unwrap();
        repo.clean(eve.public_key()).unwrap();
        assert_eq!(repo.identity_doc().unwrap().commit, removed);
        assert!(repo.remote(carol.public_key()).is_ok());
    }

    #[test]
    fn fetch_rejects_former_delegate_identity_rewind() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, added, removed) = project(&mut alice, &bob, Removal::LegacyProposal);
        let alice = alice.spawn();
        let mut eve = clone_from(&alice, eve, rid);
        eve.handle.seed(rid, Scope::All).unwrap();
        let repo = eve.storage.repository(rid).unwrap();
        let before = repo.remote(bob.public_key()).unwrap().refs;

        let source = alice.storage.repository(rid).unwrap();
        let root = source.identity_root().unwrap();
        cob::object::Storage::update(
            &source,
            bob.public_key(),
            &cob::identity::TYPENAME,
            &root.into(),
            &root,
        )
        .unwrap();
        assert_ne!(source.sign_refs(&bob).unwrap().at, before.at);
        // Serve the earlier accepted identity. After the rewind the
        // removal may no longer be valid on the source.
        source.set_identity_head_to(added).unwrap();

        let (_, remotes) = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .success()
            .unwrap();
        assert!(!remotes.contains(bob.public_key()));
        assert_eq!(repo.remote(bob.public_key()).unwrap().refs, before);
        assert_eq!(repo.identity_head().unwrap(), removed);
        assert_eq!(repo.canonical_identity_head().unwrap(), removed);
    }

    #[test]
    fn pull_preserves_deciding_vote() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, added, removed) = project(&mut alice, &bob, Removal::DecidingVote);
        let alice = alice.spawn();
        let mut eve = clone_from(&alice, eve, rid);
        eve.handle.seed(rid, Scope::All).unwrap();
        let repo = eve.storage.repository(rid).unwrap();
        let before = repo.remote(bob.public_key()).unwrap().refs;

        let source = alice.storage.repository(rid).unwrap();
        let root = source.identity_root().unwrap();
        cob::object::Storage::remove(
            &source,
            bob.public_key(),
            &cob::identity::TYPENAME,
            &root.into(),
        )
        .unwrap();
        assert_ne!(source.sign_refs(&bob).unwrap().at, before.at);
        assert_eq!(source.set_identity_head().unwrap(), added);

        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert!(result.is_success(), "{result:?}");
        assert_eq!(repo.remote(bob.public_key()).unwrap().refs, before);
        assert_eq!(repo.identity_doc().unwrap().commit, removed);
        assert_eq!(repo.canonical_identity_head().unwrap(), removed);
    }

    #[test]
    fn announcement_omits_deciding_vote() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, _) = add_bob(&mut alice, &bob);
        let mut alice = alice.spawn();
        let eve = clone_from(&alice, eve, rid);

        // Only Alice announces a new tip. Bob's namespace holds his vote.
        let id = alice.id;
        announce_removal(&mut alice, &bob, &eve, rid, [id]);
    }

    #[test]
    fn announcement_includes_unknown_delegate() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let rid = alice.project("acme", "");
        let mut alice = alice.spawn();
        let eve = clone_from(&alice, eve, rid);

        // Eve missed Bob's addition, so her local follow policy filters
        // out his namespace even though Alice announces both tips.
        let source = alice.storage.repository(rid).unwrap();
        add_bob_to(&source, &alice.signer, &bob);
        let id = alice.id;
        announce_removal(&mut alice, &bob, &eve, rid, [id, *bob.public_key()]);
    }

    fn announce_removal(
        alice: &mut NodeHandle,
        bob: &SigningKey,
        eve: &NodeHandle,
        rid: RepoId,
        namespaces: impl IntoIterator<Item = radicle::crypto::PublicKey>,
    ) {
        let source = alice.storage.repository(rid).unwrap();
        let removed = remove_bob(&source, &alice.signer, bob, Removal::DecidingVote);
        let events = eve.handle.events();
        alice.handle.announce_refs_for(rid, namespaces).unwrap();
        events
            .wait(
                |e| {
                    let Event::RefsFetched { updated, .. } = e else {
                        return None;
                    };
                    updated
                        .iter()
                        .any(|update| update.new() == Some(removed))
                        .then_some(())
                },
                DEFAULT_TIMEOUT,
            )
            .unwrap();
        let repo = eve.storage.repository(rid).unwrap();
        assert_eq!(repo.identity_head().unwrap(), removed);
        assert!(repo.remote(bob.public_key()).is_ok());
    }

    #[test]
    fn pull_ignores_behind_and_diverged_identity_histories() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, _, removed) = project(&mut alice, &bob, Removal::DecidingVote);
        let alice = alice.spawn();
        let mut eve = clone_from(&alice, eve, rid);
        let repo = eve.storage.repository(rid).unwrap();
        let source = alice.storage.repository(rid).unwrap();
        assert_eq!(repo.identity_head().unwrap(), removed);

        // Alice hands over to Eve on Eve's copy. Walking backwards from
        // Alice's older head would rediscover Bob even though he is gone.
        let mut identity = Identity::load_mut(&repo, &alice.signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.delegate(eve.id.into());
        doc.rescind(&alice.id.into()).unwrap();
        let local = identity
            .update(
                Title::new("Hand over to Eve").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        assert_eq!(repo.set_identity_head().unwrap(), local);

        let mut pull = || {
            let result = eve
                .handle
                .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
                .unwrap();
            assert!(result.is_success(), "{result:?}");
            let (_, remotes) = result.success().unwrap();
            assert!(!remotes.contains(bob.public_key()));
            assert_eq!(repo.identity_head().unwrap(), local);
        };
        pull();

        // On her own copy Alice adds Carol instead, diverging from Eve.
        add_bob_to(&source, &alice.signer, &SigningKey::mock(99));
        pull();
    }

    fn remove_namespace(repo: &radicle::storage::git::Repository, bob: &SigningKey) {
        let namespace = format!("refs/namespaces/{}/*", bob.public_key());
        for reference in repo.raw().references_glob(&namespace).unwrap() {
            reference.unwrap().delete().unwrap();
        }
    }

    #[test]
    fn startup_repairs_unreachable_proposal() {
        startup_repair(Removal::LegacyProposal, false);
    }

    #[test]
    fn startup_repairs_private_missing_vote() {
        startup_repair(Removal::DecidingVote, true);
    }

    fn startup_repair(removal: Removal, private: bool) {
        use radicle::cob::issue::cache::Issues as _;
        use radicle::cob::patch::{self, cache::Patches as _};
        use radicle::identity::Visibility;
        use radicle::storage::Namespaces;

        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let mut eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let rid = alice.project("acme", "");
        let source = alice.storage.repository(rid).unwrap();
        if private {
            let mut identity = Identity::load_mut(&source, &alice.secret_key).unwrap();
            let mut doc = identity.doc().clone().edit();
            doc.visibility = Visibility::private([eve.id.into()]);
            identity
                .update(
                    Title::new("Make private").unwrap(),
                    "",
                    &doc.verified().unwrap(),
                )
                .unwrap();
            source.set_identity_head().unwrap();
        }
        add_bob_to(&source, &alice.secret_key, &bob);
        let head = remove_bob(&source, &alice.secret_key, &bob, removal);
        let mut issues = issue::Cache::no_cache(&source, &alice.secret_key).unwrap();
        let issue = *issues
            .create(Title::new("Unchanged").unwrap(), "", &[], &[], [])
            .unwrap()
            .id();
        let tip = source.raw().head().unwrap().peel_to_commit().unwrap();
        let mut patches = patch::Cache::no_cache(&source, &alice.secret_key).unwrap();
        let patch = *patches
            .create(
                Title::new("Unchanged patch").unwrap(),
                "",
                patch::MergeTarget::Delegates,
                tip.parent_id(0).unwrap(),
                tip.id(),
                &[],
            )
            .unwrap()
            .id();
        source.sign_refs(&alice.secret_key).unwrap();

        // Model a pre-upgrade clone with an empty COB cache. Alice's refs
        // already match those on disk.
        transport::remote::mock::register(&alice.id, alice.storage.path());
        let repo = eve.storage.create(rid).unwrap();
        radicle::test::fetch(&repo, &alice.id, Namespaces::All).unwrap();
        remove_namespace(&repo, &bob);
        assert_matches!(
            repo.identity_doc(),
            Err(radicle::storage::IdentityDocError::UnacceptedRevision(id)) if id == head
        );
        eve.policies.seed(&rid, Scope::Followed).unwrap();

        let mut alice = alice.spawn();
        let mut eve = eve.spawn();
        assert!(!eve.inventory().any(|id| id == rid));
        let events = eve.handle.events();
        eve.connect(&alice);
        if private {
            // Private repositories have no public inventory announcement.
            alice.handle.announce_refs_for(rid, [alice.id]).unwrap();
        }
        events
            .wait(
                |e| {
                    matches!(
                        e, Event::RefsFetched { rid: id, remote, .. }
                            if *id == rid && *remote == alice.id
                    )
                    .then_some(())
                },
                DEFAULT_TIMEOUT,
            )
            .unwrap();

        assert_eq!(repo.identity_doc().unwrap().commit, head);
        assert!(repo.remote(bob.public_key()).is_ok());
        let issues = eve.home.issues(&repo).unwrap();
        assert!(issues.get(&issue).unwrap().is_some());
        let patches = eve.home.patches(&repo).unwrap();
        assert!(patches.get(&patch).unwrap().is_some());
        // Query the service after it has finished handling the fetch result.
        let seeds = eve.handle.seeds_for(rid, []).unwrap();
        assert_eq!(seeds.contains(&eve.id), !private);
    }

    #[test]
    fn pull_recovers_unaccepted_local_revision() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, _, removed) = project(&mut alice, &bob, Removal::DecidingVote);
        let alice = alice.spawn();
        let mut eve = clone_from(&alice, eve, rid);
        let repo = eve.storage.repository(rid).unwrap();

        // A pre-upgrade clone can have the same head as Alice but lack
        // the former delegate's namespace containing the deciding vote.
        remove_namespace(&repo, &bob);
        assert_eq!(repo.identity_head().unwrap(), removed);
        assert!(matches!(
            repo.identity_doc(),
            Err(radicle::storage::IdentityDocError::UnacceptedRevision(id)) if id == removed
        ));

        // Without a verified local identity there is no safe fallback.
        eve.handle.block(*bob.public_key()).unwrap();
        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert_matches!(result, FetchResult::Failed { .. });
        assert_eq!(repo.identity_head().unwrap(), removed);

        eve.handle.follow(*bob.public_key(), None).unwrap();
        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert!(result.is_success(), "{result:?}");
        assert_eq!(repo.identity_head().unwrap(), removed);
        assert!(repo.remote(bob.public_key()).is_ok());
        assert_eq!(repo.identity_doc().unwrap().commit, removed);
    }

    #[test]
    fn pull_stops_at_local_revision() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, added) = add_bob(&mut alice, &bob);
        let alice = alice.spawn();
        let mut eve = clone_from(&alice, eve, rid);
        let repo = eve.storage.repository(rid).unwrap();
        assert_eq!(repo.identity_head().unwrap(), added);

        let source = alice.storage.repository(rid).unwrap();
        let removed = remove_bob(&source, &alice.signer, &bob, Removal::DecidingVote);
        let mut pull = || {
            eve.handle
                .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
                .unwrap()
                .success()
                .unwrap()
                .1
        };

        // Bob is a delegate at the local revision and his vote is needed.
        assert!(pull().contains(bob.public_key()));
        assert_eq!(repo.identity_head().unwrap(), removed);

        // Once the removal is accepted, we no longer need Bob's namespace.
        assert!(!pull().contains(bob.public_key()));

        // Adding Eve should neither fetch her own namespace nor bring
        // Bob back into scope.
        let mut identity = Identity::load_mut(&source, &alice.signer).unwrap();
        let mut doc = identity.doc().clone().edit();
        doc.delegate(eve.id.into());
        let next = identity
            .update(Title::new("Add Eve").unwrap(), "", &doc.verified().unwrap())
            .unwrap();
        assert_eq!(source.set_identity_head().unwrap(), next);
        source.sign_refs(&alice.signer).unwrap();
        rad::fork_remote(rid, &alice.id, &eve.signer, &alice.storage).unwrap();
        let remotes = pull();
        assert!(!remotes.contains(&eve.id));
        assert!(!remotes.contains(bob.public_key()));
        assert_eq!(repo.identity_head().unwrap(), next);
    }

    #[test]
    fn clone_without_deciding_vote() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, _, removed) = project(&mut alice, &bob, Removal::DecidingVote);

        let alice = alice.spawn();
        let mut eve = eve.spawn();
        eve.handle.block(*bob.public_key()).unwrap();
        eve.connect(&alice);
        eve.handle.seed(rid, Scope::Followed).unwrap();
        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert_matches!(result, FetchResult::Failed { .. });
        assert!(eve.storage.repository(rid).is_err());

        // Cloning succeeds once Bob's vote is available.
        eve.handle.follow(*bob.public_key(), None).unwrap();
        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert_matches!(result, FetchResult::Success { clone: true, .. });
        let repo = eve.storage.repository(rid).unwrap();
        assert_eq!(repo.identity_head().unwrap(), removed);
    }

    #[test]
    fn delegates_can_repair_an_invalid_project_name() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = Node::init(tmp.path(), config::relay("bob"), 37);
        let rid = alice.project("acme", "");
        let mut alice = alice.spawn();
        let mut bob = clone_from(&alice, bob, rid);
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

        let old = fixtures::propose_invalid_project_name(&mut identity, &alice.signer, &fixed);
        repo.set_identity_head_to(old).unwrap();

        // Alice proposes a repair while still advertising the invalid revision.
        let mut identity = Identity::load_mut(&repo, &alice.signer).unwrap();
        let repair = identity
            .update(Title::new("Fix name").unwrap(), "", &fixed)
            .unwrap();
        assert_eq!(identity.current, old);

        let result = bob
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert!(result.is_success(), "{result:?}");
        let other = bob.storage.repository(rid).unwrap();
        assert_eq!(other.identity_head().unwrap(), old);
        assert!(other.identity_doc().unwrap().project().unwrap().is_err());
        let mut identity = Identity::load_mut(&other, &bob.signer).unwrap();
        identity.accept(&repair).unwrap();
        assert_eq!(other.set_identity_head().unwrap(), repair);

        // Alice must be able to advance from the invalid revision.
        let result = alice
            .handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert!(result.is_success(), "{result:?}");
        assert_eq!(repo.identity_head().unwrap(), repair);
        assert_eq!(repo.identity_doc().unwrap().doc, fixed);
    }

    #[test]
    fn pull_from_peer_advertising_invalid_project_name() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let rid = alice.project("acme", "");
        let source = alice.storage.repository(rid).unwrap();
        let mut identity = Identity::load_mut(&source, &alice.secret_key).unwrap();
        let valid = identity.doc().clone();
        let invalid =
            fixtures::propose_invalid_project_name(&mut identity, &alice.secret_key, &valid);
        let repaired = identity
            .update(Title::new("Fix name").unwrap(), "", &valid)
            .unwrap();
        assert_eq!(source.set_identity_head().unwrap(), repaired);
        let mut alice = alice.spawn();
        let mut eve = clone_from(&alice, eve, rid);
        let repo = eve.storage.repository(rid).unwrap();
        assert_eq!(repo.identity_head().unwrap(), repaired);

        // Alice's advertised head is stale, but she has a new issue for Eve.
        source.set_identity_head_to(invalid).unwrap();
        assert!(source.identity_doc().unwrap().project().unwrap().is_err());
        let issue = alice.issue(rid, Title::new("Bug").unwrap(), "Details");
        assert_eq!(source.identity_head().unwrap(), invalid);
        let result = eve
            .handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap();
        assert!(result.is_success(), "{result:?}");
        assert_eq!(repo.identity_head().unwrap(), repaired);
        assert_eq!(repo.identity_doc().unwrap().doc, valid);
        let issues = issue::Issues::open(&repo, ReadOnly).unwrap();
        assert!(issues.get(&issue).unwrap().is_some());
    }

    #[test]
    fn clone_with_stale_advertised_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = Node::init(tmp.path(), config::relay("eve"), 42);
        let (rid, added, removed) = project(&mut alice, &bob, Removal::DecidingVote);
        alice
            .storage
            .repository(rid)
            .unwrap()
            .set_identity_head_to(added)
            .unwrap();

        let eve = clone_from(&alice.spawn(), eve, rid);
        let repo = eve.storage.repository(rid).unwrap();
        assert_eq!(repo.identity_head().unwrap(), removed);
        assert!(repo.identity_doc_at(added).is_ok());
    }

    #[test]
    fn clean_preserves_former_delegate() {
        let tmp = tempfile::tempdir().unwrap();
        let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
        let bob = SigningKey::mock(37);
        let eve = SigningKey::mock(42);
        let (rid, _, removed) = project(&mut alice, &bob, Removal::DecidingVote);
        rad::fork_remote(rid, &alice.id, &eve, &alice.storage).unwrap();

        assert_eq!(alice.storage.clean(rid).unwrap(), vec![*eve.public_key()]);
        let repo = alice.storage.repository(rid).unwrap();
        assert!(repo.remote(bob.public_key()).is_ok());
        assert_eq!(repo.canonical_identity_head().unwrap(), removed);
        assert_eq!(repo.identity_doc().unwrap().commit, removed);
    }
}

#[test]
fn pull_repairs_invalid_identity_payload() {
    use radicle::identity::Identity;

    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);
    let rid = alice.project("acme", "");
    let repo = alice.storage.repository(rid).unwrap();
    let mut identity = Identity::load_mut(&repo, &alice.secret_key).unwrap();
    let valid = identity.doc().clone();
    let invalid = fixtures::propose_invalid_project_name(&mut identity, &alice.secret_key, &valid);
    repo.set_identity_head_to(invalid).unwrap();
    repo.sign_refs(&alice.secret_key).unwrap();

    // Eve fetched the invalid revision before payloads were validated.
    let copy = eve.storage.create(rid).unwrap();
    let (from, to) = (repo.raw().odb().unwrap(), copy.raw().odb().unwrap());
    from.foreach(|oid| {
        let object = from.read(*oid).unwrap();
        to.write(object.kind(), object.data()).unwrap();
        true
    })
    .unwrap();
    for reference in repo.raw().references().unwrap() {
        let reference = reference.unwrap();
        let Some(target) = reference.target() else {
            continue;
        };
        copy.raw()
            .reference(reference.name().unwrap(), target, true, "")
            .unwrap();
    }
    let head = repo.raw().find_reference("HEAD").unwrap();
    copy.raw()
        .set_head(head.symbolic_target().unwrap().unwrap())
        .unwrap();
    assert_eq!(copy.identity_head().unwrap(), invalid);
    assert!(copy.identity_doc().unwrap().project().unwrap().is_err());

    let repaired = identity
        .update(Title::new("Fix name").unwrap(), "", &valid)
        .unwrap();
    assert_eq!(repo.set_identity_head().unwrap(), repaired);
    repo.sign_refs(&alice.secret_key).unwrap();

    let alice = alice.spawn();
    let mut eve = eve.spawn();
    eve.handle.seed(rid, Scope::All).unwrap();
    eve.connect(&alice);
    let result = eve
        .handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    // The refs are applied before the identity head is updated.
    assert_eq!(copy.canonical_identity_head().unwrap(), repaired);
    assert!(result.is_success(), "{result:?}");
    assert_eq!(copy.identity_head().unwrap(), repaired);
    assert_eq!(copy.identity_doc().unwrap().doc, valid);
}

fn downgrade_to_legacy_sigrefs(repo: &radicle::storage::git::Repository, signer: &SigningKey) {
    let remote = signer.public_key();
    let raw = repo.raw();

    raw.find_reference(git::refs::storage::id_root(remote).as_str())
        .unwrap()
        .delete()
        .unwrap();

    let sigrefs = git::refs::storage::sigrefs(remote);
    let canonical = repo
        .references_of(remote)
        .unwrap()
        .iter()
        .filter(|(name, _)| name.as_str() != git::refs::storage::SIGREFS_BRANCH.as_str())
        .map(|(name, oid)| format!("{oid} {name}\n"))
        .collect::<String>();
    let signature =
        radicle::crypto::signature::Signer::try_sign(signer, canonical.as_bytes()).unwrap();

    let mut tree = raw.treebuilder(None).unwrap();
    tree.insert("refs", raw.blob(canonical.as_bytes()).unwrap(), 0o100644)
        .unwrap();
    tree.insert(
        "signature",
        raw.blob(&signature.to_vec()).unwrap(),
        0o100644,
    )
    .unwrap();
    let tree = raw.find_tree(tree.write().unwrap()).unwrap();
    let author =
        git::raw::Signature::now(&remote.to_string(), "anonymous@radicle.example.com").unwrap();
    let commit = raw
        .commit(None, &author, &author, "Update signed refs\n", &tree, &[])
        .unwrap();
    raw.reference(sigrefs.as_str(), commit, true, "legacy sigrefs")
        .unwrap();
}

#[test]
fn clone_founder_without_identity_root() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);
    let rid = alice.project("acme", "");
    let founder = alice.secret_key.clone();

    let alice = alice.spawn();
    let mut bob = bob.spawn();
    bob.connect(&alice);
    bob.handle.seed(rid, Scope::All).unwrap();
    assert!(
        bob.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );
    bob.disconnect(&alice);
    drop(alice);

    let doc = {
        let repo = bob.storage.repository(rid).unwrap();
        downgrade_to_legacy_sigrefs(&repo, &founder);
        repo.identity_doc().unwrap().doc
    };

    let mut eve = eve.spawn();
    eve.connect(&bob);
    eve.handle.seed(rid, Scope::All).unwrap();

    assert!(
        eve.handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );

    let cloned = eve.storage.repository(rid).unwrap();
    assert!(
        cloned
            .reference_oid(founder.public_key(), &git::refs::storage::IDENTITY_ROOT)
            .is_err()
    );
    assert_eq!(cloned.identity_doc().unwrap().doc, doc);
}

#[test]
fn fetch_up_to_date() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = bob.project("acme", "");

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    transport::local::register(alice.storage.clone());

    let _ = alice.handle.seed(acme, Scope::All).unwrap();
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    // Fetch again! This time, everything's up to date.
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert_matches!(
        result.success(),
        Some((updates, _fetched)) if updates.iter().all(|update| matches!(update, RefUpdate::Skipped { .. }))
    );
}

#[test]
fn fetch_unseeded() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let acme = bob.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    transport::local::register(alice.storage.clone());

    let _ = alice.handle.seed(acme, Scope::All).unwrap();
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    // Bob stops seeding the repository
    assert!(bob.handle.unseed(acme).unwrap());

    // Alice attempts to fetch but is unauthorized
    let result = alice
        .handle
        .fetch(acme, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert_matches!(result, FetchResult::Failed { .. });
}

#[test]
fn large_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let scale = config::scale();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let (repo, _) = fixtures::repository(tmp.path());
    let _ = fixtures::populate(&repo, scale.max(3));

    let rid = alice.project_from("acme", "", &repo);

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let bob_events = bob.handle.events();

    bob.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);

    bob_events
        .wait(
            |e| {
                matches!(e, Event::RefsFetched { updated, .. } if !updated.is_empty()).then_some(())
            },
            time::Duration::from_secs(9 * scale.max(3) as u64),
        )
        .unwrap();

    let doc = bob.storage.repository(rid).unwrap().identity_doc().unwrap();
    let proj = doc.project().unwrap().unwrap();

    assert_eq!(proj.name(), "acme");
}

#[test]
fn concurrent_fetches() {
    let tmp = tempfile::tempdir().unwrap();
    let scale = config::scale();
    let repos = scale.max(4);
    let limits = Limits {
        // By setting fetch concurrency to one less than the total number of repos,
        // we guarantee that at least one fetch will be queued while the others
        // are in progress.
        fetch_concurrency: (repos - 1).into(),
        ..Limits::default()
    };
    let mut bob_repos = HashSet::new();
    let mut alice_repos = HashSet::new();
    let mut alice = Node::init(
        tmp.path(),
        radicle::node::config::Config {
            limits: limits.clone(),
            relay: radicle::node::config::Relay::Always,
            ..config::relay("alice")
        },
        13,
    );
    let mut bob = Node::init(
        tmp.path(),
        radicle::node::config::Config {
            limits,
            relay: radicle::node::config::Relay::Always,
            ..config::relay("bob")
        },
        37,
    );

    for i in 0..repos {
        // Create a repo for Alice.
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = fixtures::repository(tmp.path());
        let _ = fixtures::populate(&repo, scale);

        let rid = alice.project_from(&format!("alice-{i}"), "", &repo);
        alice_repos.insert(rid);

        // Create a repo for Bob.
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = fixtures::repository(tmp.path());
        let _ = fixtures::populate(&repo, scale);

        let rid = bob.project_from(&format!("bob-{i}"), "", &repo);
        bob_repos.insert(rid);
    }

    // Clone repositories list for assertions so we don't assert over an empty set.
    let all_alice_repos = alice_repos.clone();
    let all_bob_repos = bob_repos.clone();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    let alice_events = alice.handle.events();
    let bob_events = bob.handle.events();

    for rid in &bob_repos {
        alice.handle.seed(*rid, Scope::All).unwrap();
    }
    for rid in &alice_repos {
        bob.handle.seed(*rid, Scope::All).unwrap();
    }
    alice.connect(&bob);

    while !bob_repos.is_empty() {
        // We're looking for a `RefsFetched` event, which signals a completed fetch.
        // We also ensure that `updated` is not empty, meaning data was actually received.
        if let Event::RefsFetched { rid, updated, .. } = alice_events.recv().unwrap()
            && !updated.is_empty()
        {
            // Once a repo is fetched, remove it from our tracking set.
            bob_repos.remove(&rid);
            log::debug!(target: "test", "{} fetched {rid} ({} left)",alice.id, bob_repos.len());
        }
    }

    while !alice_repos.is_empty() {
        if let Event::RefsFetched { rid, updated, .. } = bob_events.recv().unwrap()
            && !updated.is_empty()
        {
            // Once a repo is fetched, remove it from our tracking set.
            alice_repos.remove(&rid);
            log::debug!(target: "test", "{} fetched {rid} ({} left)", bob.id, alice_repos.len());
        }
    }

    // Positively assert empty sets, not necessary but proves test was previously broken.
    assert!(bob_repos.is_empty());
    assert!(alice_repos.is_empty());

    for rid in &all_bob_repos {
        let doc = alice
            .storage
            .repository(*rid)
            .unwrap()
            .identity_doc()
            .unwrap();
        let proj = doc.project().unwrap().unwrap();

        assert!(proj.name().starts_with("bob"));
    }
    for rid in &all_alice_repos {
        let doc = bob
            .storage
            .repository(*rid)
            .unwrap()
            .identity_doc()
            .unwrap();
        let proj = doc.project().unwrap().unwrap();

        assert!(proj.name().starts_with("alice"));
    }
}

#[test]
fn connection_crossing() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let alice = alice.spawn();
    let bob = bob.spawn();
    let preferred = alice.id.max(bob.id);

    log::debug!(target: "test", "Preferred peer is {preferred}");

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let b1 = barrier.clone();
    let b2 = barrier.clone();
    let t1 = thread::spawn({
        let mut alice = alice.handle.clone();

        move || {
            b1.wait();
            alice
                .connect(bob.id, bob.addr.into(), ConnectOptions::default())
                .unwrap()
        }
    });
    let t2 = thread::spawn({
        let mut bob = bob.handle.clone();
        move || {
            b2.wait();
            bob.connect(alice.id, alice.addr.into(), ConnectOptions::default())
                .unwrap()
        }
    });

    let r1 = t1.join().unwrap();
    let r2 = t2.join().unwrap();

    // Note that the non-preferred peer will have their outbound connection fail, and this
    // could already show up as the result of the call here (but not always).
    if preferred == alice.id {
        assert_matches!(r1, ConnectResult::Connected);
    } else {
        assert_matches!(r2, ConnectResult::Connected);
    }

    let mut iterations = 0;
    let (alice_s, bob_s, s1, s2) = loop {
        let alice_s = alice.handle.sessions().unwrap();
        let bob_s = bob.handle.sessions().unwrap();

        let s1 = alice_s.iter().find(|s| s.nid == bob.id).cloned();
        let s2 = bob_s.iter().find(|s| s.nid == alice.id).cloned();

        if let (Some(s1), Some(s2)) = (s1, s2) {
            // Wait until both sessions are fully connected
            if s1.state.is_connected() && s2.state.is_connected() {
                break (alice_s, bob_s, s1, s2);
            }
        }
        iterations += 1;
        if iterations >= 100 {
            panic!("Timeout waiting for sessions to connect");
        }
        thread::sleep(time::Duration::from_millis(50));
    };

    // We assert that they have opposite link directions.
    // In a true simultaneous crossing, the preferred peer wins the Outbound link.
    // However, due to OS thread scheduling and reactor event ordering, one peer
    // might fully establish the connection before the other even processes the dial command.
    // In all valid cases (crossing or sequential), exactly one is Outbound and one is Inbound.
    assert_ne!(
        s1.link, s2.link,
        "One must be Inbound and the other Outbound"
    );
    assert_eq!(alice_s.len(), 1);
    assert_eq!(bob_s.len(), 1);
}

#[test]
/// Alice is going to try to fetch outdated refs of Bob, from Eve. This is a non-fast-forward fetch
/// on the sigrefs branch.
fn non_fast_forward_sigrefs() {
    let tmp = tempfile::tempdir().unwrap();

    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);

    let rid = bob.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();

    alice.handle.seed(rid, Scope::All).unwrap();
    eve.handle.seed(rid, Scope::All).unwrap();

    alice.connect(&bob);
    alice.connect(&eve);
    eve.connect(&bob);

    converge([&alice, &bob, &eve]);

    // Eve fetches the initial project from Bob.
    eve.handle
        .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    // Alice fetches it too.
    let old_bob = alice
        .handle
        .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    let bob_sigrefs = bob
        .storage
        .repository(rid)
        .unwrap()
        .reference_oid(&bob.id, &radicle::storage::refs::SIGREFS_BRANCH)
        .unwrap();
    let up = old_bob
        .find_updated(
            &(*radicle::storage::refs::Special::SignedRefs.namespaced(&bob.id)).to_ref_string(),
        )
        .unwrap();
    let old_bob = match up {
        RefUpdate::Created { oid, .. } => oid,
        RefUpdate::Skipped { oid, .. } => oid,
        RefUpdate::Updated { .. } | RefUpdate::Deleted { .. } => {
            panic!("rad/sigrefs should have been created or skipped: {up:?}")
        }
    };
    assert_eq!(bob_sigrefs, old_bob);

    // Log the before Oid value of bob's 'rad/sigrefs', for debugging purposes.
    {
        let before = alice
            .storage
            .repository(rid)
            .unwrap()
            .reference_oid(&bob.id, &radicle::storage::refs::SIGREFS_BRANCH)
            .unwrap();
        log::debug!(target: "test", "bob's old 'rad/sigrefs': {before}");
    }

    // Now Eve disconnects from Bob so she doesn't fetch his update.
    eve.handle
        .command(service::Command::Disconnect(bob.id))
        .unwrap();

    // Bob updates his refs.
    bob.issue(
        rid,
        Title::new("Updated Sigrefs").unwrap(),
        "Updated sigrefs are harshing my vibes",
    );
    // Alice fetches from Bob.
    let new_bob = alice
        .handle
        .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    let bob_sigrefs = bob
        .storage
        .repository(rid)
        .unwrap()
        .reference_oid(&bob.id, &radicle::storage::refs::SIGREFS_BRANCH)
        .unwrap();
    let up = new_bob
        .find_updated(
            &(*radicle::storage::refs::Special::SignedRefs.namespaced(&bob.id)).to_ref_string(),
        )
        .unwrap();
    let new_bob = match up {
        RefUpdate::Updated { new, .. } => new,
        // FIXME: Really it shouldn't be skipped but let's see what happens
        RefUpdate::Skipped { oid, .. } => oid,
        RefUpdate::Created { .. } | RefUpdate::Deleted { .. } => {
            panic!("rad/sigrefs should have been updated {up:?}")
        }
    };
    assert_eq!(bob_sigrefs, new_bob);

    // Log the after Oid value of bob's 'rad/sigrefs', for debugging purposes.
    {
        let after = alice
            .storage
            .repository(rid)
            .unwrap()
            .reference_oid(&bob.id, &radicle::storage::refs::SIGREFS_BRANCH)
            .unwrap();
        log::debug!(target: "test", "bob's new 'rad/sigrefs': {after}");
    }

    assert_matches!(
        alice.handle.fetch(rid, eve.id, DEFAULT_TIMEOUT, None).unwrap(),
        FetchResult::Success { updated, .. }
        if updated.iter().all(|u| u.is_skipped())
    );
}

#[test]
fn outdated_sigrefs() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();

    bob.handle.seed(rid, Scope::All).unwrap();
    eve.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);
    bob.connect(&eve);
    eve.connect(&alice);
    converge([&alice, &bob, &eve]);

    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(bob.storage.contains(&rid).unwrap());
    rad::fork(rid, &bob.signer, &bob.storage).unwrap();

    eve.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(eve.storage.contains(&rid).unwrap());
    rad::fork(rid, &eve.signer, &eve.storage).unwrap();

    alice
        .handle
        .follow(eve.id, Some(Alias::new("eve")))
        .unwrap();
    alice
        .handle
        .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    let repo = alice.storage.repository(rid).unwrap();
    assert!(repo.remote(&eve.id).is_ok());

    log::debug!(target: "test", "Bob fetches from Eve..");
    assert_matches!(
        bob.handle
            .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = bob.storage.repository(rid).unwrap();
    let eve_remote = repo.remote(&eve.id).unwrap();
    let old_refs = eve_remote.refs;

    // At this stage, Alice and Bob have Eve's fork and Eve does not
    // have Bob's fork

    let issue_id = eve.issue(
        rid,
        Title::new("Outdated Sigrefs").unwrap(),
        "Outdated sigrefs are harshing my vibes",
    );
    let repo = eve.storage.repository(rid).unwrap();
    let eves_refs = repo.remote(&eve.id).unwrap().refs;

    // Get the current state of eve's refs in alice's storage
    log::debug!(target: "test", "Alice fetches from Eve..");
    assert_matches!(
        alice
            .handle
            .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = alice.storage.repository(rid).unwrap();
    let issues = issue::Issues::open(&repo, WriteAs::new(&alice.signer)).unwrap();
    assert!(
        issues.get(&issue_id).unwrap().is_some(),
        "Alice did not fetch issue {issue_id}"
    );
    let eve_remote = repo.remote(&eve.id).unwrap();
    let eves_refs_expected = eve_remote.refs;
    assert_ne!(eves_refs_expected, old_refs);
    assert_eq!(eves_refs_expected, eves_refs);

    log::debug!(target: "test", "Alice fetches from Bob..");

    alice
        .handle
        .follow(bob.id, Some(Alias::new("bob")))
        .unwrap();
    assert_matches!(
        alice
            .handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );

    // Ensure that Eve's refs have not changed after fetching the old refs from Bob.
    let repo = alice.storage.repository(rid).unwrap();
    let eve_remote = repo.remote(&eve.id).unwrap();
    let eves_refs = eve_remote.refs;

    assert_ne!(eves_refs, old_refs);
    assert_eq!(eves_refs_expected, eves_refs);
}

#[test]
fn outdated_delegate_sigrefs() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();

    bob.handle.seed(rid, Scope::All).unwrap();
    eve.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);
    bob.connect(&eve);
    eve.connect(&alice);
    converge([&alice, &bob, &eve]);

    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(bob.storage.contains(&rid).unwrap());
    rad::fork(rid, &bob.signer, &bob.storage).unwrap();

    eve.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(eve.storage.contains(&rid).unwrap());
    rad::fork(rid, &eve.signer, &eve.storage).unwrap();

    alice
        .handle
        .follow(eve.id, Some(Alias::new("eve")))
        .unwrap();
    alice
        .handle
        .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    let repo = alice.storage.repository(rid).unwrap();
    assert!(repo.remote(&eve.id).is_ok());

    log::debug!(target: "test", "Bob fetches from Eve..");
    assert_matches!(
        bob.handle
            .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = bob.storage.repository(rid).unwrap();
    let alice_remote = repo.remote(&alice.id).unwrap();
    let old_refs = alice_remote.refs;

    // At this stage, Alice and Bob have Eve's fork and Eve does not
    // have Bob's fork

    alice.issue(
        rid,
        Title::new("Outdated Sigrefs").unwrap(),
        "Outdated sigrefs are harshing my vibes",
    );
    let repo = alice.storage.repository(rid).unwrap();
    let alice_refs = repo.remote(&alice.id).unwrap().refs;

    // Get the current state of eve's refs in alice's storage
    log::debug!(target: "test", "Alice fetches from Eve..");
    assert_matches!(
        eve.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = eve.storage.repository(rid).unwrap();
    let alice_remote = repo.remote(&alice.id).unwrap();
    let alice_refs_expected = alice_remote.refs;
    assert_ne!(alice_refs_expected, old_refs);
    assert_eq!(alice_refs_expected, alice_refs);

    log::debug!(target: "test", "Alice fetches from Bob..");

    eve.handle.follow(bob.id, Some(Alias::new("bob"))).unwrap();
    assert_matches!(
        eve.handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );

    // Ensure that Eve's refs have not changed after fetching the old refs from Bob.
    let repo = eve.storage.repository(rid).unwrap();
    let alice_remote = repo.remote(&alice.id).unwrap();
    let alice_refs = alice_remote.refs;

    assert_ne!(alice_refs, old_refs);
    assert_eq!(alice_refs_expected, alice_refs);
}

#[test]
fn missing_default_branch() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.handle.seed(rid, Scope::All).unwrap();
    bob.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);
    converge([&alice, &bob]);

    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(bob.storage.contains(&rid).unwrap());

    // Fetching from still works despite not having
    // `refs/heads/master`, but has `rad/sigrefs`.
    bob.issue(
        rid,
        Title::new("Hello, Acme").unwrap(),
        "Popping in to say hello",
    );
    alice
        .handle
        .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    {
        let repo = bob.storage.repository(rid).unwrap();
        assert!(repo.canonical_head().is_ok());
        assert!(repo.canonical_identity_doc().is_ok());
        assert!(repo.head().is_ok());
    }

    // If for some reason Alice managed to delete her master reference
    {
        let repo = alice.storage.repository_mut(rid).unwrap();
        let mut r = repo
            .backend
            .find_reference(&format!("refs/namespaces/{}/refs/heads/master", alice.id))
            .unwrap();
        r.delete().unwrap();
        repo.sign_refs(&alice.signer).unwrap();
    }

    // Fetching from her will still succeed.
    assert_matches!(
        bob.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = bob.storage.repository(rid).unwrap();
    // The canonical head cannot be computed, though.
    assert!(repo.canonical_head().is_err());
}

#[test]
fn missing_delegate_default_branch() {
    use radicle::identity::Identity;
    use radicle::storage::git::Repository;
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let seed = Node::init(tmp.path(), config::relay("seed"), 7);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut seed = seed.spawn();

    let bob_events = bob.handle.events();

    alice.handle.seed(rid, Scope::All).unwrap();
    bob.handle.seed(rid, Scope::All).unwrap();
    seed.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&seed);
    converge([&seed]);
    bob.connect(&seed);

    bob.handle
        .fetch(rid, seed.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    bob_events
        .wait(
            |e| {
                matches!(e, Event::RefsFetched { updated, .. } if !updated.is_empty()).then_some(())
            },
            DEFAULT_TIMEOUT,
        )
        .unwrap();
    assert!(bob.storage.contains(&rid).unwrap());

    let bob_key = *bob.signer.public_key();

    // Helper to assert that Bob's default branch is not in storage
    let assert_bobs_default_is_missing = |repo: &Repository| {
        let doc = repo.identity_doc().unwrap();
        let project = doc.project().unwrap().unwrap();
        let default_branch = repo.reference(
            &bob_key,
            &radicle::git::refs::branch(project.default_branch()),
        );
        assert!(matches!(
            default_branch,
            Err(e) if e.is_not_found()
        ));
    };

    // Add Bob as a delegate to the identity document
    {
        let repo = alice.storage.repository(rid).unwrap();
        let mut identity = Identity::load_mut(&repo, &alice.signer).unwrap();
        let doc = repo
            .identity_doc()
            .unwrap()
            .doc
            .with_edits(|doc| {
                doc.delegate(bob.signer.public_key().into());
            })
            .unwrap();
        let rev = identity
            .update(Title::new("Add Bob").unwrap(), "", &doc)
            .unwrap();
        repo.set_identity_head_to(rev).unwrap();

        let new = repo.identity_doc().unwrap().doc;
        assert!(
            new.is_delegate(&bob_key.into()),
            "Bob must be a delegate after the update"
        );
    }

    // We ensure that Bob does not have the default branch
    let repo = bob.storage.repository(rid).unwrap();
    assert_bobs_default_is_missing(&repo);

    // Create an issue to ensure there are new refs to fetch
    let issue = bob.issue(
        rid,
        Title::new("Delegate Issue").unwrap(),
        "Further investigation into delegates",
    );
    let assert_bobs_issue_exists = |repo: &Repository| {
        let issue_ref = radicle::git::refs::storage::cob_with_namespace(
            bob.signer.public_key(),
            &radicle::cob::issue::TYPENAME,
            &issue,
        );
        assert!(repo.backend.find_reference(issue_ref.as_str()).is_ok(),);
    };

    // The seed fetches from Bob and checks that:
    // a) Bob's default branch is still missing
    // b) Bob's issue is there
    assert_matches!(
        seed.handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    {
        let repo = seed.storage.repository(rid).unwrap();
        assert_bobs_default_is_missing(&repo);
        assert_bobs_issue_exists(&repo);
    }

    // Do the same for Alice
    assert_matches!(
        alice
            .handle
            .fetch(rid, seed.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    {
        let repo = alice.storage.repository(rid).unwrap();
        assert_bobs_default_is_missing(&repo);
        assert_bobs_issue_exists(&repo);
    }

    // Check that Bob can still fetch from the seed
    assert_matches!(
        bob.handle
            .fetch(rid, seed.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
}

#[test]
fn background_foreground_fetch() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let eve = Node::init(tmp.path(), config::relay("eve"), 42);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let alice_events = alice.handle.events();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();

    bob.handle.seed(rid, Scope::Followed).unwrap();
    eve.handle.seed(rid, Scope::Followed).unwrap();
    alice.connect(&bob);
    alice.connect(&eve);
    converge([&alice, &bob, &eve]);

    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(bob.storage.contains(&rid).unwrap());
    rad::fork(rid, &bob.signer, &bob.storage).unwrap();

    eve.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(eve.storage.contains(&rid).unwrap());
    rad::fork(rid, &eve.signer, &eve.storage).unwrap();

    // Alice fetches Eve's fork and we make note of the sigrefs
    alice
        .handle
        .follow(eve.id, Some(Alias::new("eve")))
        .unwrap();
    alice
        .handle
        .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    let repo = alice.storage.repository(rid).unwrap();
    assert!(repo.remote(&eve.id).is_ok());
    let repo = alice.storage.repository(rid).unwrap();
    let eve_remote = repo.remote(&eve.id).unwrap();
    let old_refs = eve_remote.refs;

    // Eve creates an issue, updating their refs, and we make note of
    // the new refs
    eve.issue(
        rid,
        Title::new("Outdated Sigrefs").unwrap(),
        "Outdated sigrefs are harshing my vibes",
    );
    let repo = eve.storage.repository(rid).unwrap();
    let eves_refs = repo.remote(&eve.id).unwrap().refs;

    // Alice follows Bob and they make a new change and announce it,
    // this initiates a background fetch for Alice from Bob
    alice
        .handle
        .follow(bob.id, Some(Alias::new("bob")))
        .unwrap();
    bob.issue(
        rid,
        Title::new("Concurrent fetches").unwrap(),
        "Concurrent fetches are harshing my vibes",
    );
    bob.handle.announce_refs_for(rid, [bob.id]).unwrap();
    alice_events
        .wait(
            |e| matches!(e, Event::RefsAnnounced { .. }).then_some(()),
            DEFAULT_TIMEOUT,
        )
        .unwrap();

    // Alice initiates a fetch from Eve and we ensure that we get the
    // updated refs from Eve, and the fetch from Bob should not
    // interfere
    log::debug!(target: "test", "Alice fetches from Eve..");
    assert_matches!(
        alice
            .handle
            .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = alice.storage.repository(rid).unwrap();
    let eve_remote = repo.remote(&eve.id).unwrap();
    let eves_refs_expected = eve_remote.refs;
    assert_ne!(eves_refs_expected, old_refs);
    assert_eq!(eves_refs_expected, eves_refs);
}

#[test]
/// Alice is offline while Bob pushes some changes to the repo. When Alice reconnects,
/// she is made aware of the changes via the `subscribe` message, and fetches from the seed.
fn catchup_on_refs_announcements() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let bob_id = bob.id;
    let seed = Node::init(tmp.path(), config::relay("seed"), 7);
    let acme = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut seed = seed.spawn();

    bob.handle.seed(acme, Scope::All).unwrap();
    seed.handle.seed(acme, Scope::All).unwrap();

    alice.connect(&seed);
    seed.has_repository(&acme);
    alice.disconnect(&seed);
    bob.connect(&seed);
    bob.has_repository(&acme);

    log::debug!(target: "test", "Bob creating his issue..");
    bob.issue(acme, Title::new("Bob's issue").unwrap(), "[..]");
    bob.handle.announce_refs_for(acme, [bob.id]).unwrap();

    log::debug!(target: "test", "Waiting for seed to fetch Bob's refs from Bob..");
    seed.has_remote_of(&acme, &bob.id); // Seed fetches Bob's refs.
    bob.disconnect(&seed);
    bob.shutdown();

    log::debug!(target: "test", "Alice re-connects to the seed..");
    alice.connect(&seed);
    alice.has_remote_of(&acme, &bob_id);
}

#[test]
fn multiple_offline_inits() {
    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let acme = alice.project("acme", "");
    let radcliffe = alice.project("radcliffe", "");
    let cobs = alice.project("cobs", "");
    let projects = [acme, radcliffe, cobs];

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    for rid in &projects {
        bob.handle.seed(*rid, Scope::All).unwrap();
    }

    alice.connect(&bob).converge([&bob]);

    for repo in bob.storage.repositories().unwrap().infos {
        assert!(projects.contains(&repo.rid), "Bob is missing {}", repo.rid);
    }
}

#[test]
fn channel_reader_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let limits = radicle::node::config::Limits {
        fetch_pack_receive: radicle::node::config::FetchPackSizeLimit::bytes(1000),
        ..radicle::node::config::Limits::default()
    };
    let bob = Node::init(
        tmp.path(),
        Config {
            limits,
            ..config::relay("bob")
        },
        37,
    );
    let acme = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    let updated = bob.handle.seed(acme, Scope::All).unwrap();
    assert!(updated);

    let result = bob
        .handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(!result.is_success());

    let FetchResult::Failed { reason } = result else {
        panic!("fetch result must be failed")
    };
    // Either gitoxide will error by being unable to consume the packet, or the
    // byte limit error will be returned
    assert!(
        reason.contains("Failed to consume the pack sent by the remote")
            || reason.contains("exceeded number of allowed bytes"),
        "actual: {reason}"
    );
}

#[test]
fn fetch_emits_canonical_ref_update() {
    let tmp = tempfile::tempdir().unwrap();
    let scale = config::scale();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let (repo, _) = fixtures::repository(tmp.path());
    let _ = fixtures::populate(&repo, scale.max(3));

    let rid = alice.project_from("acme", "", &repo);

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let bob_events = bob.handle.events();

    bob.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);

    let result = bob
        .handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    // Drain all the events including initial `CanonicalRefUpdated`
    // from fetch
    while bob_events.try_recv().is_ok() {}

    let default_branch: git::fmt::Qualified = {
        let repo = alice.storage.repository(rid).unwrap();
        let proj = repo.identity_doc().unwrap().project().unwrap().unwrap();
        git::fmt::lit::refs_heads(proj.default_branch()).into()
    };

    alice.commit_to(rid, &default_branch);

    alice.handle.announce_refs_for(rid, [alice.id]).unwrap();

    bob_events
        .wait(
            |e| {
                matches!(e, Event::CanonicalRefUpdated { refname, .. } if *refname == default_branch)
                    .then_some(())
            },
            time::Duration::from_secs(9 * scale as u64),
        )
        .unwrap();
}

#[test]
fn non_fast_forward_identity_doc() {
    use radicle::identity::Identity;

    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), Config::test(Alias::new("alice")), 13);
    let bob = Node::init(tmp.path(), Config::test(Alias::new("bob")), 37);
    let eve = Node::init(tmp.path(), Config::test(Alias::new("eve")), 42);
    let alice_laptop = Node::init(tmp.path(), Config::test(Alias::new("alice-laptop")), 113);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut alice_laptop = alice_laptop.spawn();
    let mut bob = bob.spawn();
    let bob_events = bob.handle.events();
    let mut eve = eve.spawn();

    let has_issue = |node: &NodeHandle, issue: &cob::ObjectId| -> bool {
        let repo = node.storage.repository(rid).unwrap();
        repo.contains(**issue).unwrap()
    };

    alice.connect(&alice_laptop);
    alice.connect(&bob);
    alice.connect(&eve);
    eve.connect(&bob);
    eve.connect(&alice_laptop);

    // Due to permissive relaying, we need to lock down the scope for the RID.
    //
    // See: [`radicle-protocol::service::Service::relay()`] and
    //      [`radicle-protocol::service::Service::relay_announcement()`]
    alice.handle.seed(rid, Scope::Followed).unwrap();

    // Bob and Eve have the same state for the repository
    bob.handle.seed(rid, Scope::Followed).unwrap();
    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    alice_laptop.handle.seed(rid, Scope::All).unwrap();
    alice_laptop
        .handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    // Alice pushes new references to her laptop
    let issue = alice_laptop.issue(
        rid,
        "Feature #1".parse().unwrap(),
        "Implementing new feature",
    );

    // Eve will fetch these references since her scope is "all"
    eve.handle.seed(rid, Scope::All).unwrap();
    eve.handle
        .fetch(rid, alice_laptop.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(has_issue(&eve, &issue));

    bob_events
        .wait(
            |e| matches!(e, Event::RefsAnnounced { nid, .. } if *nid == eve.id).then_some(()),
            DEFAULT_TIMEOUT,
        )
        .unwrap();

    // Alice updates the identity of the document to include her laptop
    let (prev, next) = {
        let repo = alice.storage.repository(rid).unwrap();
        let mut identity = Identity::load_mut(&repo, &alice.signer).unwrap();
        let prev = identity.current;
        let doc = repo
            .identity_doc()
            .unwrap()
            .doc
            .with_edits(|raw| raw.delegate(alice_laptop.id.into()))
            .unwrap();
        let rev = identity
            .update(Title::new("Add Laptop").unwrap(), "", &doc)
            .unwrap();
        repo.set_identity_head_to(rev).unwrap();
        (prev, rev)
    };

    assert!(!has_issue(&alice, &issue));

    // Bob fetches from Alice and we see the identity document was updated.
    //
    // Bob does not have the issue because Alice does not have the updates from
    // Alice's Laptop.
    let result = bob
        .handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(matches!(result, FetchResult::Success { .. }));
    assert!(!has_issue(&bob, &issue));
    let repo = bob.storage.repository(rid).unwrap();
    let identity = Identity::load_mut(&repo, &bob.signer).unwrap();
    assert_eq!(identity.current, next);
    assert_eq!(identity.parent, Some(prev));

    // Bob fetches from Eve, the identity document should remain the same, but
    // since Bob now knows that Alice's Laptop is a delegate, the issue should
    // be fetched.
    bob.handle
        .fetch(rid, eve.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(matches!(result, FetchResult::Success { .. }));
    assert!(has_issue(&bob, &issue));
    let repo = bob.storage.repository(rid).unwrap();
    let identity = Identity::load_mut(&repo, &bob.signer).unwrap();
    assert_eq!(identity.current, next);
    assert_eq!(identity.parent, Some(prev));
}

#[test]
fn block_active_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    alice.connect(&bob);
    converge([&alice, &bob]);

    let events = alice.handle.events();
    assert!(alice.handle.block(bob.id).unwrap());

    events
        .wait(
            |e| matches!(e, Event::PeerDisconnected { nid, .. } if *nid == bob.id).then_some(()),
            DEFAULT_TIMEOUT,
        )
        .unwrap();

    let sessions = alice.handle.sessions().unwrap();
    assert!(sessions.iter().all(|s| s.nid != bob.id));
}

#[test]
fn block_prevents_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    assert!(alice.handle.block(bob.id).unwrap());

    let result = alice
        .handle
        .connect(bob.id, bob.addr.into(), ConnectOptions::default())
        .unwrap();

    assert_matches!(result, ConnectResult::Disconnected { .. });

    let events = alice.handle.events();
    bob.connect(&alice);

    // Alice receives Bob's inbound connection, but disconnects from him.
    events
        .wait(
            |e| matches!(e, Event::PeerDisconnected { nid, .. } if *nid == bob.id).then_some(()),
            time::Duration::from_secs(10),
        )
        .unwrap();

    let sessions = alice.handle.sessions().unwrap();
    assert!(sessions.iter().all(|s| s.nid != bob.id));
}

#[test]
fn block_prevents_fetch() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let mut bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let rid = bob.project("acme", "");

    let mut alice = alice.spawn();
    let bob = bob.spawn();

    assert!(alice.handle.block(bob.id).unwrap());

    let result = alice
        .handle
        .fetch(rid, bob.id, time::Duration::from_secs(5), None)
        .unwrap();

    assert_matches!(result, FetchResult::Failed { .. });
}

#[test]
fn fetch_does_not_contain_rad_sigrefs_parent() {
    use radicle::storage::refs::SIGREFS_PARENT;

    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let rid = alice.project("acme", "");

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();

    bob.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);
    converge([&alice, &bob]);

    bob.handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(bob.storage.contains(&rid).unwrap());
    rad::fork(rid, &bob.signer, &bob.storage).unwrap();

    let issue_id = alice.issue(
        rid,
        Title::new("No rad/sigrefs-parent").unwrap(),
        "sigrefs are harshing my vibes",
    );
    let repo = alice.storage.repository(rid).unwrap();
    let alice_signed_refs = repo.remote(&alice.id).unwrap().refs;

    log::debug!(target: "test", "Bob fetches from Alice..");
    assert_matches!(
        bob.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap(),
        FetchResult::Success { .. }
    );
    let repo = bob.storage.repository(rid).unwrap();
    let issues = issue::Issues::open(&repo, ReadOnly).unwrap();
    assert!(
        issues.get(&issue_id).unwrap().is_some(),
        "Bob did not fetch issue {issue_id}"
    );

    let repo = bob.storage.repository(rid).unwrap();
    let alice_remote = repo.remote(&alice.id).unwrap();

    assert_eq!(alice_signed_refs.refs(), alice_remote.refs());
    assert!(alice_remote.refs().get(&SIGREFS_PARENT).is_none());
}

#[test]
fn fetch_emits_canonical_ref_update_partial_glob() {
    let tmp = tempfile::tempdir().unwrap();
    let scale = config::scale();
    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);

    let (repo, _) = fixtures::repository(tmp.path());
    let rid = alice.project_from("acme", "", &repo);

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let bob_events = bob.handle.events();

    {
        let repo = alice.storage.repository(rid).unwrap();
        let mut identity = radicle::identity::Identity::load_mut(&repo, &alice.signer).unwrap();
        let doc = repo
            .identity_doc()
            .unwrap()
            .doc
            .with_edits(|raw| {
                let crefs = serde_json::json!({
                    "rules": {
                        "refs/heads/main*": {
                            "threshold": 1,
                            "allow": "delegates"
                        }
                    }
                });

                raw.payload.insert(
                    radicle::identity::doc::PayloadId::canonical_refs().clone(),
                    radicle::identity::doc::Payload::from(crefs),
                );
            })
            .unwrap();

        let rev = identity
            .update(Title::new("Add main* rule").unwrap(), "", &doc)
            .unwrap();
        repo.set_identity_head_to(rev).unwrap();
    }

    bob.handle.seed(rid, Scope::All).unwrap();
    alice.connect(&bob);

    let result = bob
        .handle
        .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();
    assert!(result.is_success());

    let target_branch: git::fmt::Qualified = git::fmt::qualified!("refs/heads/main-2026q2");
    alice.commit_to(rid, &target_branch);
    alice.handle.announce_refs_for(rid, [alice.id]).unwrap();

    bob_events
        .wait(
            |e| {
                matches!(e, Event::CanonicalRefUpdated { refname, .. } if *refname == target_branch)
                    .then_some(())
            },
            time::Duration::from_secs(9 * scale as u64),
        )
        .unwrap();
}

#[test]
fn identity_resurrect_propagates_via_scope_all_delegate() {
    use radicle::cob::identity::{Identity, State};
    use radicle::identity::Visibility;

    let tmp = tempfile::tempdir().unwrap();

    let mut alice = Node::init(tmp.path(), config::relay("alice"), 13);
    let bob = Node::init(tmp.path(), config::relay("bob"), 37);
    let seed = Node::init(tmp.path(), config::relay("seed"), 42);
    let mallory = SigningKey::mock(99);

    let rid = alice.project("acme", "");

    // Create Bob's remote namespace in Alice's storage so threshold = 2 validates,
    // then add Bob as a co-delegate with threshold = 2.
    // Alice then proposes `r2` (making the repo private) and immediately redacts it.
    rad::fork_remote(rid, &alice.id, &bob.secret_key, &alice.storage).unwrap();
    let (root, r2, r2_redact) = {
        let repo = alice.storage.repository(rid).unwrap();
        let root = repo.identity_root().unwrap();
        let mut identity = Identity::load_mut(&repo, &alice.secret_key).unwrap();

        let mut doc = identity.doc().clone().edit();
        doc.delegate(bob.id.into());
        doc.threshold = 2;
        let r1 = identity
            .update(Title::new("Add Bob").unwrap(), "", &doc.verified().unwrap())
            .unwrap();
        repo.set_identity_head_to(r1).unwrap();

        let mut private_doc = identity.doc().clone().edit();
        private_doc.visibility = Visibility::private([]);
        let r2 = identity
            .update(
                Title::new("Make private").unwrap(),
                "",
                &private_doc.verified().unwrap(),
            )
            .unwrap();
        assert_eq!(identity.revision(&r2).unwrap().state, State::Active);

        let r2_redact = identity.redact(r2).unwrap();
        assert!(matches!(
            identity.revision(&r2).unwrap().state,
            State::Redacted(_)
        ));
        assert_eq!(
            identity.revisions().filter(|r| r.is_active()).count(),
            0,
            "no active revisions should exist after redaction"
        );

        repo.sign_refs(&alice.secret_key).unwrap();
        repo.sign_refs(&bob.secret_key).unwrap();
        (root, r2, r2_redact)
    };

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut seed = seed.spawn();

    // Alice uses `Scope::Followed`, follows only Bob, and blocks Mallory.
    alice.handle.seed(rid, Scope::Followed).unwrap();
    alice
        .handle
        .follow(bob.id, Some(Alias::new("bob")))
        .unwrap();
    alice.handle.block(*mallory.public_key()).unwrap();

    // Bob and Seed use `Scope::All` (the default seeding policy).
    bob.handle.seed(rid, Scope::All).unwrap();
    seed.handle.seed(rid, Scope::All).unwrap();

    alice.connect(&seed);
    bob.connect(&seed);
    alice.connect(&bob);
    converge([&alice, &bob, &seed]);

    assert!(
        seed.handle
            .fetch(rid, alice.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );
    assert!(
        bob.handle
            .fetch(rid, seed.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );

    // Mallory takes Alice's redacted proposal commit `r2` (its tree + legacy tree gpgsig)
    // and re-wraps it on top of `r2_redact` under Mallory's own namespace on the seed.
    let wrapper = {
        let repo = seed.storage.repository_mut(rid).unwrap();
        let wrapper =
            radicle::test::cob::reparent_as_tree_only(&repo, r2, r2_redact, None, 1700000100);

        let mallory_key = mallory.public_key();
        let cob_ref = format!(
            "refs/namespaces/{}/refs/cobs/{}/{}",
            mallory_key,
            *radicle::cob::identity::TYPENAME,
            root
        );
        let id_ref = format!("refs/namespaces/{}/refs/rad/id", mallory_key);
        repo.raw()
            .reference(&cob_ref, wrapper.into(), true, "")
            .unwrap();
        repo.raw()
            .reference(&id_ref, root.into(), true, "")
            .unwrap();
        repo.sign_refs(&mallory).unwrap();

        wrapper
    };

    // Bob (`Scope::All`) fetches from the seed.
    // Mallory's tree-only replay is unreachable from Alice's identity ref.
    assert!(
        bob.handle
            .fetch(rid, seed.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );
    {
        let bob_repo = bob.storage.repository(rid).unwrap();
        let bob_id = Identity::load(&bob_repo).unwrap();
        assert!(
            bob_id.revision(&wrapper).is_none(),
            "tree-only replay must be rejected when absent from the author’s history"
        );
    }

    // Bob performs a normal identity operation (proposing an unrelated description change).
    // Since `wrapper` was rejected during evaluation, it is not included as a parent.
    {
        let bob_repo = bob.storage.repository_mut(rid).unwrap();
        let mut bob_id = Identity::load_mut(&bob_repo, &bob.signer).unwrap();
        let mut doc = bob_id.doc().clone().edit();
        let proj = doc
            .project()
            .unwrap()
            .unwrap()
            .update(None, "Updated by Bob".to_owned(), None)
            .unwrap();
        doc.payload.insert(
            radicle::identity::doc::PayloadId::project().clone(),
            proj.into(),
        );
        bob_id
            .update(
                Title::new("Bob's proposal").unwrap(),
                "",
                &doc.verified().unwrap(),
            )
            .unwrap();
        bob_repo.sign_refs(&bob.signer).unwrap();
    }

    // Alice (`Scope::Followed`, Mallory blocked) fetches from Bob.
    // `wrapper` does not propagate to Alice.
    assert!(
        alice
            .handle
            .fetch(rid, bob.id, DEFAULT_TIMEOUT, None)
            .unwrap()
            .is_success()
    );
    {
        let alice_repo = alice.storage.repository(rid).unwrap();
        assert!(alice_repo.remote(mallory.public_key()).is_err());

        let alice_id = Identity::load(&alice_repo).unwrap();
        assert!(
            alice_id.revision(&wrapper).is_none(),
            "resurrected revision must not reach Alice"
        );
    }
}
