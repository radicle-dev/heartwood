use core::panic;
use std::str::FromStr;

use radicle::node::{Alias, Handle as _};
use radicle::prelude::RepoId;

#[allow(unused_imports)]
use radicle_log::test::Logger;

mod util;
use util::environment::Environment;

mod commands {
    mod checkout;
    mod clone;
    mod cob;
    #[cfg(unix)]
    mod external;
    mod git;
    mod id;
    mod inbox;
    mod init;
    mod issue;
    mod jj;
    mod node;
    mod patch;
    mod policy;
    mod remote;
    #[cfg(unix)]
    mod sigpipe;
    mod sync;
    mod utility;
    mod watch;
    mod workflow;
}

/// A utility to check that some program can be executed with a `--version`
/// argument and exits successfully.
///
/// On Unix, an exit status of 127 is interpreted as "command not found".
///
/// # Panics
///
/// If there is an error executing the program other than the program not being
/// found, or the program does not exit successfully.
fn program_reports_version(program: &str) -> bool {
    use std::io::ErrorKind;
    use std::process::{Command, Stdio};

    let found = match Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .status()
    {
        Err(e) if e.kind() == ErrorKind::NotFound => false,
        Err(e) => panic!("failure to execute `{program}`: {e}"),
        Ok(status) if status.success() => true,
        #[cfg(unix)]
        Ok(status) if status.code() == Some(127) => false,
        Ok(status) => panic!("executing `{program}` resulted in status {status}"),
    };

    if !found {
        log::warn!(target: "test", "`{program}` not found.");
    }

    found
}

#[test]
fn rad_remote() {
    let mut environment = Environment::new();
    let alice = environment.relay("alice");
    let bob = environment.relay("bob");
    let eve = environment.relay("eve");
    let rid = RepoId::from_str("z42hL2jL4XNk6K8oHQaSWfMgCL7ji").unwrap();
    // Set up a test repository.
    environment.repository(&alice);

    environment.test("rad-init", &alice).unwrap();

    let mut alice = alice.spawn();
    let mut bob = bob.spawn();
    let mut eve = eve.spawn();
    alice
        .handle
        .follow(bob.id, Some(Alias::new("bob")))
        .unwrap();
    alice
        .handle
        .follow(eve.id, Some(Alias::new("eve")))
        .unwrap();

    bob.connect(&alice);
    bob.routes_to(&[(rid, alice.id)]);
    bob.fork(rid, bob.home.path()).unwrap();
    alice.has_remote_of(&rid, &bob.id);

    eve.connect(&alice);
    eve.routes_to(&[(rid, alice.id)]);
    eve.fork(rid, eve.home.path()).unwrap();
    alice.has_remote_of(&rid, &eve.id);

    environment.test("rad-remote", &alice).unwrap();
}
