use crate::util::environment::Environment;

#[test]
fn rad_workflow() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");

    environment.repository(&alice);

    environment.test("workflow/1-new-project", &alice).unwrap();

    let alice = alice.spawn();
    let mut bob = bob.spawn();

    bob.connect(&alice).converge([&alice]);

    environment.test("workflow/2-cloning", &bob).unwrap();
    environment.cd(&bob, "heartwood");
    environment
        .tests(
            ["workflow/3-issues", "workflow/4-patching-contributor"],
            &bob,
        )
        .unwrap();

    environment
        .test("workflow/5-patching-maintainer", &alice)
        .unwrap();

    environment
        .test("workflow/6-pulling-contributor", &bob)
        .unwrap();
}
