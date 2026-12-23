#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn checks_versions_before_loading_the_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let git = tmp.path().join("git");
    fs::write(&git, "#!/bin/sh\necho git version \"$TEST_GIT_VERSION\"\n").unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();

    let mut node = Command::new(env!("CARGO_BIN_EXE_radicle-node"));
    node.env("PATH", tmp.path()).env("RAD_HOME", tmp.path());

    let check = |node: &mut Command, expected: &str| {
        let output = node.output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let logs = String::from_utf8_lossy(&output.stdout);
        assert!(logs.contains(expected), "expected {expected:?} in {logs}");
    };

    node.env("TEST_GIT_VERSION", "2.47.0");
    check(&mut node, "error retrieving OpenSSH version");

    let ssh = tmp.path().join("ssh");
    fs::write(
        &ssh,
        r#"#!/bin/sh
[ "$*" = "-V" ] || exit 1
echo "$TEST_SSH_VERSION" >&2
exit "${TEST_SSH_STATUS:-0}"
"#,
    )
    .unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();

    node.env("TEST_SSH_VERSION", "OpenSSH_9.5");
    for (version, expected) in [
        (
            "2.46.9",
            "Git 2.47.0 or later is required, found Git 2.46.9",
        ),
        ("2.47.0", "config.json"),
        ("2.48.1.windows.1", "config.json"),
        ("unknown", "malformed git version"),
    ] {
        check(node.env("TEST_GIT_VERSION", version), expected);
    }

    node.env("TEST_GIT_VERSION", "2.47.0");
    for (version, expected) in [
        (
            "OpenSSH_9.4p9",
            "OpenSSH 9.5 or later is required, found OpenSSH 9.4",
        ),
        ("OpenSSH_9.5p1 Debian-1, OpenSSL 3.0", "config.json"),
        ("OpenSSH_for_Windows_9.5p1, LibreSSL 3.8.2", "config.json"),
        ("OpenSSH_10.0, LibreSSL 4.1.0", "config.json"),
        ("OpenSSH_9.5p", "malformed OpenSSH version"),
        ("unknown", "malformed OpenSSH version"),
    ] {
        check(node.env("TEST_SSH_VERSION", version), expected);
    }
    node.env("TEST_SSH_VERSION", "OpenSSH_9.5");
    check(node.env("TEST_SSH_STATUS", "1"), "ssh -V failed");
}
