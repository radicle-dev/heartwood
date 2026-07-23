use std::str::FromStr as _;

use radicle::node::config::ConnectAddress;
use radicle::node::policy::Scope;
use radicle::node::{Alias, Handle as _};
use radicle::node::{DEFAULT_TIMEOUT, PeerAddr};
use radicle::prelude::RepoId;
use radicle::profile;

use crate::util::environment::Environment;

#[test]
fn rad_inspect() {
    let mut environment = Environment::new();
    let profile = environment.profile("alice");

    environment.repository(&profile);

    environment
        .tests(["rad-init", "rad-inspect"], &profile)
        .unwrap();

    // Inspect the same working copy with an empty Radicle home.
    environment
        .formula("rad-inspect-noauth")
        .unwrap()
        .env("RAD_HOME", environment.tempdir().join(".radicle").display())
        .assert();
}

#[test]
fn rad_inspect_relative_worktrees() {
    Environment::alice(["rad-init", "rad-inspect-relative-worktrees"]);
}

#[test]
fn rad_config() {
    let mut environment = Environment::new();
    let alias = Alias::new("alice");
    let profile = environment.profile_with(profile::Config {
        preferred_seeds: vec![
            radicle::node::config::seeds::RADICLE_NODE_BOOTSTRAP_IRIS
                .clone()
                .first()
                .unwrap()
                .clone(),
        ],
        ..profile::Config::new(alias)
    });

    environment.test("rad-config", &profile).unwrap();
}

#[test]
fn rad_warn_old_nodes() {
    use std::str::FromStr as _;

    let mut environment = Environment::new();
    let alias = Alias::new("alice");

    let mut config = profile::Config::new(alias);

    config.preferred_seeds = vec![
        ConnectAddress::from(
            PeerAddr::from_str(
                "z6MkrLMMsiPWUcNPHcRajuMi9mDfYckSoJyPwwnknocNYPm7@seed.radicle.garden:8776",
            )
            .unwrap(),
        ),
        ConnectAddress::from(
            PeerAddr::from_str(
                "z6Mkmqogy2qEM2ummccUthFEaaHvyYmYBYh3dbe9W4ebScxo@rosa.radicle.xyz:8776",
            )
            .unwrap(),
        ),
    ];

    config.node.connect = [
        ConnectAddress::from(
            PeerAddr::from_str(
                "z6Mkmqogy2qEM2ummccUthFEaaHvyYmYBYh3dbe9W4ebScxo@ash.radicle.garden:8776",
            )
            .unwrap(),
        ),
        ConnectAddress::from(
            PeerAddr::from_str(
                "z6MkrLMMsiPWUcNPHcRajuMi9mDfYckSoJyPwwnknocNYPm7@iris.radicle.xyz:8776",
            )
            .unwrap(),
        ),
    ]
    .into_iter()
    .collect();

    let profile = environment.profile_with(config);
    environment.test("rad-warn-old-nodes", &profile).unwrap();
}

#[test]
fn rad_warn_ipv6() {
    let mut environment = Environment::new();
    let alias = Alias::new("alice");
    let profile = environment.profile_with(profile::Config::new(alias));

    let config = serde_json::json!({
        "preferredSeeds": [
            "z6MkvUJtYD9dHDJfpevWRT98mzDDpdAtmUjwyDSkyqksUr7C@2001:db8::1:8776"
        ],
        "node": {
            "alias": "alice",
            "connect": [
                "z6MkvUJtYD9dHDJfpevWRT98mzDDpdAtmUjwyDSkyqksUr7C@2001:db8::2:8776"
            ],
            "externalAddresses": [
                "2001:db8::3:8776"
            ]
        }
    });

    std::fs::write(
        profile.home.config(),
        serde_json::to_string_pretty(&config).unwrap(),
    )
    .unwrap();

    environment.test("rad-warn-ipv6", &profile).unwrap();
}

#[test]
fn rad_clean() {
    let mut environment = Environment::new();
    let alice = environment.node("alice");
    let bob = environment.node("bob");
    let eve = environment.node("eve");

    // Set up a test project.
    let acme = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();
    environment.repository(&alice);
    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();
    alice.handle.seed(acme, Scope::All).unwrap();
    eve.handle.seed(acme, Scope::Followed).unwrap();

    bob.connect(&alice).converge([&alice]);
    eve.connect(&alice).converge([&alice]);

    eve.handle
        .fetch(acme, alice.id, DEFAULT_TIMEOUT, None)
        .unwrap();

    bob.fork(acme, bob.home.path()).unwrap();
    bob.announce(acme, 1, bob.home.path()).unwrap();
    bob.has_remote_of(&acme, &alice.id);
    alice.has_remote_of(&acme, &bob.id);
    eve.has_remote_of(&acme, &alice.id);

    environment.formula("rad-clean").unwrap().assert();
}

#[test]
fn rad_self() {
    let mut environment = Environment::new();
    let alice = environment.node_with(radicle::node::Config {
        external_addresses: vec!["seed.alice.acme:8776".parse().unwrap()],
        ..radicle::node::Config::test(Alias::new("alice"))
    });

    environment.test("rad-self", &alice).unwrap();
}

#[test]
fn rad_help() {
    Environment::alice(["rad-help"]);
}

#[test]
fn rad_auth() {
    Environment::new()
        .test("rad-auth", &Alias::new("alice"))
        .unwrap();
}

#[test]
fn rad_key_mismatch() {
    let mut environment = Environment::new();
    let alice = environment.profile("alice");
    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    // Replace the public key with one that does not match the secret key anymore.
    std::fs::write(alice.home.path().join("keys").join("radicle.pub"), "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIE6Ul/D+P0I/Hl1JVOWGS8Z589us9FqKQXWv8OMOpKCh snakeoil\n").unwrap();

    environment.test("rad-key-mismatch", &alice).unwrap();
}

#[test]
fn rad_auth_errors() {
    Environment::new()
        .test("rad-auth-errors", &Alias::new("alice"))
        .unwrap();
}

#[cfg(unix)]
#[test]
fn rad_diff() {
    if std::env::consts::OS == "macos" {
        // macOS's `sed` requires an argument for `-i`, which we don't provide
        // in the example. Providing it makes the test fail on Linux.
        // Since this command is deprecated anyway, we just skip macOS.
        return;
    }

    let environment = Environment::new();
    let alice = Alias::new("alice");
    environment.repository(&alice);
    environment.test("rad-diff", &alice).unwrap();
}

#[test]
fn framework_home() {
    let mut environment = Environment::new();
    environment.profile("alice");
    environment.profile("bob");

    environment.formula("framework/home").unwrap().assert();
}
