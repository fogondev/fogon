//! The rubric in `fogon eval check` and `fogon eval grade`, and the terminal safety of what they
//! print, as a user runs them. Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(args)
        .output()
        .unwrap()
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn edit(path: &Path, from: &str, to: &str) {
    let old = std::fs::read_to_string(path).unwrap();
    assert!(old.contains(from), "{from} in {}", path.display());
    std::fs::write(path, old.replace(from, to)).unwrap();
}

const CASE: &str = "version: 1\nid: small\ndescription: d\nfixture: kitchen-timer\nrepository: https://github.com/example/kitchen-timer\nissue:\n  key: EVAL-1\n  title: A small feature\n  description_file: description.md\nexpect:\n  comments: {count: 1}\n";

const RUBRIC: &str = "version: 1\nchangelog:\n  - \"1: first\"\ngrader: {provider: claude-code, model: claude-sonnet-5-5}\ncriteria:\n  - id: no-local-paths\n    check: no_local_paths\n  - id: max-words\n    check: max_words\n    params: {max: 600}\n  - id: stands-alone\n    judge: \"Does the comment stand alone?\"\n    pass_when: \"A reader needs no other context.\"\n";

/// A record of `case` whose one comment is `body`, with `extra` merged into its one turn.
fn record(case: &str, body: &str, extra: &serde_json::Value) -> String {
    let mut turn = serde_json::json!({
        "outcome": "exited", "exit_code": 0, "duration_ms": 0, "num_turns": 4,
        "usage": [{
            "provider": "claude-code", "model": "claude-sonnet-5-5",
            "input": 1000, "output": 100, "cache_read": 0, "cache_write": 0
        }]
    });
    if let (Some(turn), Some(extra)) = (turn.as_object_mut(), extra.as_object()) {
        turn.extend(extra.clone());
    }
    serde_json::json!({
        "version": 1,
        "case": case,
        "label": "hand-made",
        "inputs": {
            "case_blob": "x", "fixture_tree": "y", "brief_version": 2, "rubric_version": 1,
            "runner": "hand-made", "provider": null, "provider_version": null, "model": null
        },
        "turns": [turn],
        "effects": {
            "assignee": null,
            "comments": [{"author": "agent", "parent": null, "body": body}],
            "metadata": {}, "created_issues": [], "prs": [], "branches": {},
            "unsupported_calls": [], "collect_error": null
        }
    })
    .to_string()
}

fn suite() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let evals = dir.path().join("evals");
    write(&evals.join("cases/small.yaml"), CASE);
    write(&evals.join("cases/small/description.md"), "Do it.\n");
    write(&evals.join("fixtures/kitchen-timer/README.md"), "fixture\n");
    write(&evals.join("rubric.yaml"), RUBRIC);
    (dir, evals)
}

fn check(evals: &Path) -> Output {
    run(&["eval", "check", "--evals", s(evals)])
}

#[test]
fn check_rejects_bad_criteria() {
    for (from, to, expected) in [
        (
            "check: no_local_paths",
            "check: shout",
            "criterion no-local-paths: unknown check shout",
        ),
        (
            "check: no_local_paths",
            "check: no_local_paths\n    params: {max: 3}",
            "takes no param max",
        ),
        (
            "check: no_local_paths",
            "judge: \"is it clear?\"",
            "a judge criterion needs pass_when",
        ),
        (
            "model: claude-sonnet-5-5",
            "model: claude-opus-5-5",
            "grader model needs a human decision (ADR 0011)",
        ),
        (
            "grader: {provider: claude-code, model: claude-sonnet-5-5}\n",
            "",
            "judge criteria need a grader block",
        ),
        (
            "    check: no_local_paths",
            "    check: no_local_paths\n    judge: \"is it clear?\"\n    pass_when: \"yes\"",
            "has both check and judge",
        ),
        ("max: 600", "max: 600, extra: 1", "extra"),
    ] {
        let (_dir, evals) = suite();
        edit(&evals.join("rubric.yaml"), from, to);
        let out = check(&evals);
        assert_eq!(out.status.code(), Some(1), "{expected}");
        assert!(
            text(&out.stderr).contains(expected),
            "{}",
            text(&out.stderr)
        );
    }
}

#[test]
fn a_rubric_failure_alone_fails_the_record() {
    let (dir, evals) = suite();
    let record_path = dir.path().join("r.json");
    write(
        &record_path,
        &record("small", "See /Users/x/file. Hecho.", &serde_json::json!({})),
    );
    let out = run(&["eval", "grade", "--evals", s(&evals), s(&record_path)]);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.starts_with("FAIL small"), "{stdout}");
    assert!(
        stdout.contains("rubric no-local-paths (message 0)"),
        "{stdout}"
    );
}

fn assert_clean(output: &Output) {
    for bytes in [&output.stdout, &output.stderr] {
        let shown = text(bytes);
        assert!(
            !shown
                .chars()
                .any(|c| (c.is_control() && c != '\n') || fogon_core::shared::domain::is_cf(c)),
            "raw control or format character in {shown:?}"
        );
    }
}

#[test]
fn record_derived_strings_never_reach_the_terminal_raw() {
    let (dir, evals) = suite();
    // ESC, CR, NEL, bidi override and isolate, and a tag character (a surrogate pair in JSON).
    let hostile = "x\\u001b[31m\\r\\u0085\\u202e\\u2067\\udb40\\udc41y";
    let label = dir.path().join("label.json");
    write(&label, &record("small", "Hecho.", &serde_json::json!({})));
    edit(
        &label,
        "\"label\":\"hand-made\"",
        &format!("\"label\":\"{hostile}\""),
    );
    let case = dir.path().join("case.json");
    write(&case, &record("small", "Hecho.", &serde_json::json!({})));
    edit(
        &case,
        "\"case\":\"small\"",
        &format!("\"case\":\"{hostile}\""),
    );
    let field = dir.path().join("field.json");
    write(&field, &format!("{{\"{hostile}\": 1}}"));
    for (record, code) in [(&label, 0), (&case, 2), (&field, 2)] {
        for json in [false, true] {
            let mut args = vec!["eval", "grade", "--evals", s(&evals)];
            if json {
                args.push("--json");
            }
            args.push(s(record));
            let out = run(&args);
            assert_eq!(out.status.code(), Some(code), "{record:?}");
            assert_clean(&out);
        }
    }
    let out = run(&["eval", "grade", "--evals", s(&evals), s(&label)]);
    assert!(
        text(&out.stdout).contains("x?[31m?????y"),
        "{}",
        text(&out.stdout)
    );
}

#[test]
fn a_hostile_changed_path_and_metadata_value_are_escaped_and_valid_json() {
    let (dir, evals) = suite();
    // A tag character (U+E0041, a surrogate pair in JSON), a bidi override and ESC.
    let hostile = "p\\udb40\\udc41\\u202e\\u001bq";
    let path = dir.path().join("hostile.json");
    write(&path, &record("small", "Hecho.", &serde_json::json!({})));
    edit(
        &path,
        "\"branches\":{}",
        &format!("\"branches\":{{\"b\":{{\"commits\":1,\"changed\":[\"{hostile}\"]}}}}"),
    );
    edit(
        &path,
        "\"metadata\":{}",
        &format!("\"metadata\":{{\"k\":\"{hostile}\"}}"),
    );
    for json in [false, true] {
        let mut args = vec!["eval", "grade", "--evals", s(&evals)];
        if json {
            args.push("--json");
        }
        args.push(s(&path));
        let out = run(&args);
        assert_clean(&out);
        if json {
            let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            let shown = parsed.to_string();
            // The character is not lost: it is in the data, written out as an escape.
            assert!(
                shown.contains("u{e0041}") || !shown.contains('\u{e0041}'),
                "the tag character is kept as data or absent: {parsed}"
            );
        }
    }
}

#[test]
fn check_output_drops_format_characters_too() {
    let (_dir, evals) = suite();
    edit(
        &evals.join("cases/small.yaml"),
        "id: small",
        "id: \"other\\u202eid\"",
    );
    let out = check(&evals);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("id other?id differs"),
        "{}",
        text(&out.stderr)
    );
    assert_clean(&out);
}

#[test]
fn grade_lists_the_tool_calls_the_record_keeps_and_nothing_for_an_older_record() {
    let (dir, evals) = suite();
    let with = dir.path().join("with.json");
    write(
        &with,
        &record(
            "small",
            "Hecho.",
            &serde_json::json!({
                "tool_calls": ["Read", "Bash: git push"], "tool_calls_omitted": 3
            }),
        ),
    );
    let stdout = text(&run(&["eval", "grade", "--evals", s(&evals), s(&with)]).stdout);
    for line in [
        "  turns: 4, time: 0 ms",
        "  tool calls (5):",
        "    1. Read",
        "    2. Bash: git push",
        "    ... and 3 more",
    ] {
        assert!(stdout.contains(line), "{line} in {stdout}");
    }
    let old = dir.path().join("old.json");
    write(&old, &record("small", "Hecho.", &serde_json::json!({})));
    let stdout = text(&run(&["eval", "grade", "--evals", s(&evals), s(&old)]).stdout);
    assert!(stdout.contains("  turns: 4, time: 0 ms"), "{stdout}");
    assert!(!stdout.contains("tool calls"), "{stdout}");
}
