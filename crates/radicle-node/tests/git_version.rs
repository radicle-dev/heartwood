#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn checks_git_before_loading_the_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let git = tmp.path().join("git");
    fs::write(&git, "#!/bin/sh\necho git version \"$TEST_GIT_VERSION\"\n").unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();

    let mut node = Command::new(env!("CARGO_BIN_EXE_radicle-node"));
    node.env("PATH", tmp.path()).env("RAD_HOME", tmp.path());

    for (version, expected) in [
        (
            "2.46.9",
            "Git 2.47.0 or later is required, found Git 2.46.9",
        ),
        ("2.47.0", "config.json"),
        ("2.48.1.windows.1", "config.json"),
        ("unknown", "malformed git version"),
    ] {
        let output = node.env("TEST_GIT_VERSION", version).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let logs = String::from_utf8_lossy(&output.stdout);
        assert!(logs.contains(expected), "{version}: {logs}");
    }
}
