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
    let reply = radicle::test::cob::store_tree_only_entry(
        &repo,
        &bob.secret_key,
        &issue::TYPENAME,
        vec![*id],
        &[issue::Action::Comment {
            body: "Try a clean build.".to_owned(),
            reply_to: Some(*id),
            embeds: vec![],
        }],
        vec![],
    );
    radicle::test::cob::publish(&repo, &bob.secret_key, &issue::TYPENAME, &id, reply);
    let tip = issues
        .get_mut(&id)
        .unwrap()
        .comment("That worked.", reply, [])
        .unwrap();

    // Alice's cached reply depends on Bob's now unreachable comment.
    let name = cob_with_namespace(&bob.id, &issue::TYPENAME, &id);
    repo.backend
        .find_reference(&name)
        .unwrap()
        .delete()
        .unwrap();

    issues.write(&id).unwrap();

    env.formula("rad-issue-follow")
        .unwrap()
        .bind("repo", rid)
        .unwrap()
        .bind("issue", id)
        .unwrap()
        .bind("tip", tip)
        .unwrap()
        .assert();
}
