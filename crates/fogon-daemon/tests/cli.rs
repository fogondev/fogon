//! The `fogond` binary as a user runs it.

#![allow(clippy::expect_used)] // a test helper may panic

use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_fogond"))
        .args(args)
        .output()
        .expect("the binary runs");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[test]
fn prints_its_name_and_version() {
    let Run { code, stdout, .. } = run(&["--version"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout.trim(),
        format!("fogond {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn describes_itself_in_the_help() {
    let Run { code, stdout, .. } = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert!(
        stdout.contains("Fogón daemon: the local API the CLI and the desktop app will use."),
        "help was: {stdout}"
    );
}

#[test]
fn rejects_unknown_arguments_as_a_usage_error() {
    let Run { code, stderr, .. } = run(&["--no-such-flag"]);
    assert_eq!(code, Some(2), "clap exits with 2 on a usage error");
    assert!(stderr.contains("--no-such-flag"), "stderr was: {stderr}");
}
