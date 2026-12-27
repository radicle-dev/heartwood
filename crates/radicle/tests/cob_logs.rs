#![cfg(feature = "test")]

use std::sync::Mutex;

use radicle::cob::{self, issue, stream::CobStream as _};
use radicle::crypto::{Signer as _, SigningKey};
use radicle::storage::git::cob::DraftStore;
use radicle::test::{cob::store_tree_only_entry, setup::NodeWithRepo};

// Keep the process-wide logger isolated from the library tests.
struct Warnings(Mutex<Vec<String>>);

impl log::Log for Warnings {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == "cob" && metadata.level() == log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            self.0.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[test]
fn unreachable_changes_identify_the_repository_and_object() {
    static WARNINGS: Warnings = Warnings(Mutex::new(Vec::new()));
    let alice = NodeWithRepo::default();
    let repo = &*alice.repo;
    let bob = SigningKey::mock(42);
    let name = &*issue::TYPENAME;
    let comment = |body: &str| issue::Action::Comment {
        body: body.into(),
        reply_to: None,
        embeds: vec![],
    };
    let root = store_tree_only_entry(
        repo,
        &alice.signer,
        name,
        vec![],
        &[comment("Issue")],
        vec![],
    );
    let reply = store_tree_only_entry(repo, &bob, name, vec![root], &[comment("Reply")], vec![]);
    let id = root.into();
    // Alice publishes Bob's tree-signed change, but Bob has no ref for it.
    radicle::test::cob::publish(repo, &alice.signer, name, &id, reply);

    log::set_logger(&WARNINGS).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    let address = format!("{}/cob/{name}/{id}", repo.id);
    let check = || {
        let mut warnings = WARNINGS.0.lock().unwrap();
        assert_eq!(warnings.len(), 1);
        let warning = warnings.pop().unwrap();
        assert!(warning.contains(&address), "{warning}");
        assert!(warning.contains(&bob.public_key().to_string()), "{warning}");
        assert!(
            warning.contains(&format!("Change {reply} is unreachable")),
            "{warning}"
        );
    };

    assert!(
        cob::get::<issue::Issue, _>(repo, name, &id)
            .unwrap()
            .is_some()
    );
    check();
    let drafts = DraftStore::new(repo, *alice.signer.public_key());
    assert!(
        cob::get::<issue::Issue, _>(&drafts, name, &id)
            .unwrap()
            .is_some()
    );
    check();
    let _ops = issue::IssueStream::init(id, repo).all().unwrap();
    check();
}
