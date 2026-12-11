//! `fogon turn-meter` (E-002), the `PostToolUse` hook, run as Claude Code runs it: the event on
//! stdin, one JSON object (or nothing) on stdout, exit 0 always.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn hook(stdin: &str) -> Output {
    hook_with(stdin, &[])
}

fn hook_with(stdin: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .arg("turn-meter")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn transcript(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("session.jsonl");
    let message = |id: &str, call: &str, output: u64, at: &str| {
        serde_json::json!({
            "type": "assistant", "timestamp": at,
            "message": {"id": id, "model": "m", "usage": {"input_tokens": 100, "output_tokens": output},
                "content": [{"type": "tool_use", "id": call, "name": "Bash", "input": {"command": "ls"}}]}
        })
        .to_string()
    };
    // The first entry is old on purpose: the elapsed time is long, whatever the clock.
    let lines = [
        message("msg_a", "toolu_1", 10, "2020-01-02T03:04:05Z"),
        message("msg_a", "toolu_2", 40, "2020-01-02T03:04:06Z"),
        message("msg_b", "toolu_3", 5, "2020-01-02T03:05:00Z"),
    ];
    std::fs::write(&path, lines.join("\n")).unwrap();
    path
}

#[test]
fn it_prints_the_json_that_adds_the_meter_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = transcript(dir.path());
    let event = serde_json::json!({
        "hook_event_name": "PostToolUse", "tool_name": "Bash", "transcript_path": path
    });
    let out = hook(&event.to_string());
    assert_eq!(out.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    let line = json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    // msg_a counts once at its highest output (100 + 40), msg_b once (100 + 5): 245 tokens.
    assert!(
        line.starts_with("turn meter: tool call 3, 245 tokens so far, "),
        "{line}"
    );
    assert!(line.ends_with(" since the run started"), "{line}");
    assert!(String::from_utf8_lossy(&out.stderr).is_empty());
}

#[test]
fn with_limits_it_shows_the_use_against_them_and_stops_the_run_far_over_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = transcript(dir.path());
    let event = serde_json::json!({"hook_event_name": "PostToolUse", "transcript_path": path});
    // The first call of the transcript is from 2020: the run is long over any deadline.
    let out = hook_with(
        &event.to_string(),
        &["--tokens", "100000", "--minutes", "60"],
    );
    assert_eq!(out.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["continue"], false);
    let line = json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        line.starts_with("turn meter: call 3 · tokens 245 of 100k · "),
        "{line}"
    );
    assert!(line.contains(" min of 60"), "{line}");
    assert!(line.contains("limit reached"), "{line}");
    // A limit that is not a number is the CLI's own usage error, never a silent no-op.
    let out = hook_with(&event.to_string(), &["--tokens", "lots"]);
    assert_ne!(out.status.code(), Some(0));
}

#[test]
fn whatever_cannot_be_read_prints_nothing_and_exits_0() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.jsonl");
    std::fs::write(&empty, "").unwrap();
    let missing = dir.path().join("missing.jsonl");
    for event in [
        String::new(),
        "not json".to_owned(),
        "{}".to_owned(),
        serde_json::json!({"transcript_path": missing}).to_string(),
        serde_json::json!({"transcript_path": dir.path()}).to_string(),
        serde_json::json!({"transcript_path": empty}).to_string(),
    ] {
        let out = hook(&event);
        assert_eq!(out.status.code(), Some(0), "{event}");
        assert!(out.stdout.is_empty(), "{event}: {:?}", out.stdout);
    }
}
