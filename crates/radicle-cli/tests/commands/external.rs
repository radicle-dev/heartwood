use std::os::unix::fs::symlink;
use std::process::Command;

#[test]
fn exit_code_is_propagated_without_further_output() {
    // `rad` itself serves as the external command `rad-rad`.
    let bin = tempfile::tempdir().unwrap();
    symlink(env!("CARGO_BIN_EXE_rad"), bin.path().join("rad-rad")).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rad"))
        .args(["rad", "--no-such-option"])
        .env("PATH", bin.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);

    // The exit code of `clap` for a usage error.
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(!stderr.contains("exited with an error"), "{stderr}");
}
