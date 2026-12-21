use crate::util::environment::Environment;

#[test]
fn rad_issue() {
    Environment::alice(["rad-init", "rad-issue"]);
}

#[test]
fn rad_issue_list() {
    Environment::alice(["rad-init", "rad-issue", "rad-issue-list"]);
}

#[test]
fn rad_issue_follow() {
    use radicle::cob::{Title, issue};
    use radicle::git::refs::storage::cob_with_namespace;
    use radicle::node::policy::Scope;
    use radicle::storage::ReadStorage as _;

    let mut env = Environment::new();
    let mut alice = env.node("alice");
    let bob = env.node("bob");
    let rid = alice.project("heartwood", "");
    alice.policies.seed(&rid, Scope::Followed).unwrap();
    let repo = alice.storage.repository(rid).unwrap();
    let mut issues = alice.home.issues_mut(&repo, &alice.secret_key).unwrap();
    let id = *issues
        .create(
            Title::new("Build fails").unwrap(),
            "The build fails on Linux.",
            &[],
            &[],
            [],
        )
        .unwrap()
        .id();
    let mut bob_issues = alice.home.issues_mut(&repo, &bob.secret_key).unwrap();
    let reply = bob_issues
        .get_mut(&id)
        .unwrap()
        .comment("Try a clean build.", *id, [])
        .unwrap();
    issues
        .get_mut(&id)
        .unwrap()
        .comment("That worked.", reply, [])
        .unwrap();

    // Alice's reply keeps Bob's comment in the history without his ref.
    let name = cob_with_namespace(&bob.id, &issue::TYPENAME, &id);
    repo.backend
        .find_reference(&name)
        .unwrap()
        .delete()
        .unwrap();

    env.formula("rad-issue-follow")
        .unwrap()
        .bind("repo", rid)
        .unwrap()
        .bind("issue", id)
        .unwrap()
        .assert();
}
