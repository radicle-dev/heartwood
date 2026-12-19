use crate::util::environment::Environment;

#[test]
fn rad_checkout() {
    let mut environment = Environment::new();
    let mut alice = environment.node("alice");
    alice.project("heartwood", "Radicle Heartwood Protocol & Stack");

    environment.test("rad-checkout", &alice).unwrap();

    if cfg!(target_os = "linux") {
        environment
            .test("rad-checkout-repo-config-linux", &alice)
            .unwrap();
    } else if cfg!(target_os = "macos") {
        environment
            .test("rad-checkout-repo-config-macos", &alice)
            .unwrap();
    }
}
