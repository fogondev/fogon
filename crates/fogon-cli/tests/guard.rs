//! `fogon guard` as Claude Code runs it: event on stdin, exit code and stderr (AC 3, S1).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::json;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn guard(args: &[&str], stdin: &[u8]) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .arg("guard")
        .args(args)
        .env("HOME", "/Users/fogon")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    let mut pipe = child.stdin.take().unwrap();
    let input = stdin.to_vec();
    // The guard stops reading at its bound, so a long write may end in a broken pipe.
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(&input);
    });
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn policy(dir: &tempfile::TempDir) -> String {
    let path = dir.path().join("policy.json");
    let text = json!({
        "station": "developer", "write": ["**"], "deny_write": ["Makefile"],
        "commands": ["git"], "network": false,
    });
    std::fs::write(&path, text.to_string()).unwrap();
    path.to_str().unwrap().to_owned()
}

fn event(dir: &tempfile::TempDir, command: &str) -> Vec<u8> {
    json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": dir.path()})
        .to_string()
        .into_bytes()
}

#[test]
fn an_allowed_call_exits_zero_and_prints_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let run = guard(&["--policy", &policy(&dir)], &event(&dir, "git status"));
    assert_eq!(run.code, Some(0));
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "");
}

#[test]
fn a_blocked_call_exits_two_with_one_line_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let run = guard(
        &["--policy", &policy(&dir)],
        &event(&dir, "curl example.com"),
    );
    assert_eq!(run.code, Some(2));
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "fogon policy (developer): command not allowed for this agent: curl\n"
    );
}

/// FOGO-30: a glob in a command word can hide a forbidden word, so it is refused.
#[test]
fn a_glob_without_a_path_start_exits_two() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("auth"), "x").unwrap();
    let run = guard(
        &["--policy", &policy(&dir)],
        &event(&dir, "git pu?h origin x"),
    );
    assert_eq!(run.code, Some(2));
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "fogon policy (developer): glob needs a ./ or / prefix, or quotes: pu?h\n"
    );
}

#[test]
fn anything_unreadable_or_malformed_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let good = policy(&dir);
    let missing = dir.path().join("nope.json");
    let not_json = dir.path().join("bad.json");
    std::fs::write(&not_json, "not json").unwrap();
    let cases: Vec<(Vec<&str>, Vec<u8>, &str)> = vec![
        (
            vec![],
            event(&dir, "ls"),
            "fogon policy (?): unreadable policy\n",
        ),
        (
            vec!["--policy", missing.to_str().unwrap()],
            event(&dir, "ls"),
            "fogon policy (?): unreadable policy\n",
        ),
        (
            vec!["--policy", not_json.to_str().unwrap()],
            event(&dir, "ls"),
            "fogon policy (?): invalid policy, run `fogon permissions install`\n",
        ),
        (
            vec!["--policy", &good],
            b"not json".to_vec(),
            "fogon policy (developer): malformed event\n",
        ),
        (
            vec!["--policy", &good],
            json!({"tool_name": "Bash", "tool_input": {"command": 7}, "cwd": "/tmp"})
                .to_string()
                .into_bytes(),
            "fogon policy (developer): malformed event\n",
        ),
        (
            vec!["--policy", &good],
            vec![b' '; 2 * 1024 * 1024],
            "fogon policy (developer): malformed event\n",
        ),
    ];
    for (args, stdin, stderr) in cases {
        let run = guard(&args, &stdin);
        assert_eq!(run.code, Some(2), "{args:?}");
        assert_eq!(run.stdout, "");
        assert_eq!(run.stderr, stderr, "{args:?}");
    }
}

#[test]
fn an_argument_error_blocks_too() {
    let run = guard(&["--no-such-flag"], b"{}");
    assert_eq!(run.code, Some(2));
    assert_eq!(run.stdout, "");
}
