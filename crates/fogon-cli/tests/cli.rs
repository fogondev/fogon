//! The `fogon` binary as a user runs it.

#![allow(clippy::expect_used)] // a test helper may panic

use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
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
    // `fogon <version> (<commit>)`: the commit the binary was built from, `unknown` without git.
    let line = stdout.trim();
    let rest = line
        .strip_prefix(&format!("fogon {} (", env!("CARGO_PKG_VERSION")))
        .and_then(|r| r.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{line}"));
    assert!(
        rest == "unknown"
            || (7..=40).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_hexdigit()),
        "{line}"
    );
}

#[test]
fn describes_itself_in_the_help() {
    let Run { code, stdout, .. } = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert!(
        stdout.contains("Fogón command line: init, login, sync, doctor and project."),
        "help was: {stdout}"
    );
}

#[test]
fn rejects_unknown_arguments_as_a_usage_error() {
    let Run { code, stderr, .. } = run(&["--no-such-flag"]);
    assert_eq!(code, Some(2), "clap exits with 2 on a usage error");
    assert!(stderr.contains("--no-such-flag"), "stderr was: {stderr}");
}

/// The commands the previous orchestrator needed are gone: no message, help text or demo points at `fogon adopt` or
/// `fogon doctor --host`.
#[test]
fn no_message_points_at_a_command_that_no_longer_exists() {
    fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                for needle in ["fogon adopt", "doctor --host", "`adopt`"] {
                    if text.contains(needle) {
                        found.push(format!("{}: {needle}", path.display()));
                    }
                }
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for place in [
        "fogon-cli/src",
        "fogon-core/src",
        "fogon-daemon/src",
        "fogon-provider-emulator/examples",
        "fogon-provider-emulator/README.md",
    ] {
        let path = crates.join(place);
        if path.is_dir() {
            walk(&path, &mut found);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            for needle in ["fogon adopt", "doctor --host"] {
                if text.contains(needle) {
                    found.push(format!("{}: {needle}", path.display()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
