//! The `fogond` binary as a user runs it.

#![allow(clippy::expect_used)] // a test helper may panic

use std::process::Command;

fn run(args: &[&str]) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_fogond"))
        .args(args)
        .output()
        .expect("the binary runs");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn prints_its_name_and_version() {
    let (ok, stdout) = run(&["--version"]);
    assert!(ok);
    assert_eq!(
        stdout.trim(),
        format!("fogond {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn describes_itself_in_the_help() {
    let (ok, stdout) = run(&["--help"]);
    assert!(ok);
    assert!(
        stdout.contains("Fogón daemon: the local API the CLI and the desktop app will use."),
        "help was: {stdout}"
    );
}

#[test]
fn rejects_unknown_arguments() {
    let (ok, _) = run(&["--no-such-flag"]);
    assert!(!ok);
}
