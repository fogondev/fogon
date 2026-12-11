//! `fogon eval check` and `fogon eval grade` as a user runs them, on a small suite built here and
//! on broken copies of it. Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn fogon(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

const CASE: &str = "version: 1\nid: small\ndescription: d\nfixture: kitchen-timer\nrepository: https://github.com/example/kitchen-timer\nissue:\n  key: EVAL-1\n  title: A small feature\n  description_file: description.md\nexpect:\n  comments: {count: 1}\n";

const RUBRIC: &str = "version: 1\nchangelog:\n  - \"1: first\"\ngrader: {provider: claude-code, model: claude-sonnet-5-5}\ncriteria:\n  - id: no-local-paths\n    check: no_local_paths\n  - id: max-words\n    check: max_words\n    params: {max: 50}\n  - id: stands-alone\n    judge: \"Does the comment stand alone?\"\n    pass_when: \"A reader needs no other context.\"\n";

/// A record of the case `small` whose one comment is `body`.
fn record(case: &str, body: &str) -> String {
    serde_json::json!({
        "version": 1,
        "case": case,
        "label": "hand-made",
        "inputs": {
            "case_blob": "x", "fixture_tree": "y", "brief_version": 2, "rubric_version": 1,
            "runner": "hand-made", "provider": null, "provider_version": null, "model": null
        },
        "turns": [{
            "outcome": "exited", "exit_code": 0, "duration_ms": 10, "num_turns": 1,
            "usage": [{
                "provider": "claude-code", "model": "claude-sonnet-5-5",
                "input": 120_000, "output": 4_000, "cache_read": 0, "cache_write": 0
            }]
        }],
        "effects": {
            "assignee": null,
            "comments": [{"author": "agent", "parent": null, "body": body}],
            "metadata": {}, "created_issues": [], "prs": [], "branches": {},
            "unsupported_calls": [], "collect_error": null
        }
    })
    .to_string()
}

/// A suite with one case, its fixture, a rubric and two records.
fn suite() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let evals = dir.path().join("evals");
    write(&evals.join("cases/small.yaml"), CASE);
    write(&evals.join("cases/small/description.md"), "Do it.\n");
    write(&evals.join("fixtures/kitchen-timer/README.md"), "fixture\n");
    write(&evals.join("rubric.yaml"), RUBRIC);
    write(
        &evals.join("records/small.pass.json"),
        &record("small", "Hecho en la rama."),
    );
    write(
        &evals.join("records/small.fail.json"),
        &record("small", "see /Users/someone/work"),
    );
    (dir, evals)
}

fn check(evals: &Path) -> (Option<i32>, String, String) {
    let out = fogon(&["eval", "check", "--evals", path_str(evals)]);
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

fn edit(path: &Path, from: &str, to: &str) {
    let old = std::fs::read_to_string(path).unwrap();
    assert!(old.contains(from), "{from} in {}", path.display());
    std::fs::write(path, old.replace(from, to)).unwrap();
}

/// Breaks a copy of the suite and returns what `check` says.
fn broken(mutate: impl FnOnce(&Path)) -> (Option<i32>, String, String) {
    let (_dir, evals) = suite();
    mutate(&evals);
    check(&evals)
}

#[test]
fn the_suite_is_valid() {
    let (_dir, evals) = suite();
    let (code, out, err) = check(&evals);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out, "evals: ok (1 cases, rubric v1, 2 records)\n");
}

/// `(what is broken, text to find in the case file, replacement, what check must say)`.
const CASE_EDITS: [(&str, &str, &str, &str); 5] = [
    (
        "unknown field",
        "id: small",
        "id: small\nsurprise: 1",
        "cases/small: ",
    ),
    (
        "a role is not part of a case any more",
        "id: small",
        "id: small\nrole: developer",
        "cases/small: ",
    ),
    (
        "id differs",
        "id: small",
        "id: other",
        "id other differs from the file name",
    ),
    (
        "dot dot",
        "description_file: description.md",
        "description_file: ../small/description.md",
        "is not a relative path inside the suite",
    ),
    (
        "unknown fixture",
        "fixture: kitchen-timer",
        "fixture: nowhere",
        "fixture nowhere: not found",
    ),
];

#[test]
fn each_problem_in_a_case_is_reported_with_exit_1() {
    for (name, from, to, expected) in CASE_EDITS {
        let (code, out, err) = broken(|evals| edit(&evals.join("cases/small.yaml"), from, to));
        assert_eq!(code, Some(1), "{name}: {out}{err}");
        assert!(err.contains(expected), "{name}: {err}");
        assert_eq!(out, "", "{name}");
    }
}

#[test]
fn a_missing_file_and_a_bad_record_are_reported() {
    let (code, _out, err) = broken(|evals| {
        std::fs::remove_file(evals.join("cases/small/description.md")).unwrap();
    });
    assert_eq!(code, Some(1));
    assert!(
        err.contains("description_file description.md: not found"),
        "{err}"
    );

    let (code, _out, err) = broken(|evals| {
        edit(
            &evals.join("records/small.pass.json"),
            "\"case\":\"small\"",
            "\"case\":\"ghost\"",
        );
    });
    assert_eq!(code, Some(1));
    assert!(
        err.contains("records/small.pass: names the missing case ghost"),
        "{err}"
    );

    let (code, _out, err) = broken(|evals| {
        std::fs::write(evals.join("records/bad.json"), "{}").unwrap();
    });
    assert_eq!(code, Some(1));
    assert!(err.contains("records/bad: invalid record"), "{err}");
}

#[test]
fn the_header_criteria_of_the_old_rubric_are_refused() {
    let (code, _out, err) = broken(|evals| {
        edit(
            &evals.join("rubric.yaml"),
            "check: max_words",
            "check: header_valid",
        );
    });
    assert_ne!(code, Some(0), "{err}");
}

#[cfg(unix)]
#[test]
fn a_symlink_leaving_the_suite_is_reported() {
    let (dir, evals) = suite();
    let outside = dir.path().join("secret.md");
    std::fs::write(&outside, "outside").unwrap();
    let file = evals.join("cases/small/description.md");
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&outside, &file).unwrap();
    let (code, _out, err) = check(&evals);
    assert_eq!(code, Some(1), "{err}");
    assert!(
        err.contains("description_file description.md: leaves the evals directory"),
        "{err}"
    );
}

#[test]
fn an_unreadable_directory_is_exit_2() {
    let (code, _out, err) = check(Path::new("/nonexistent-evals"));
    assert_eq!(code, Some(2));
    assert!(
        err.contains("evals: cannot read /nonexistent-evals/cases"),
        "{err}"
    );
}

#[test]
fn grade_prints_a_readable_report_and_exit_1_when_any_fails() {
    let (_dir, evals) = suite();
    let pass = evals.join("records/small.pass.json");
    let fail = evals.join("records/small.fail.json");
    let out = fogon(&[
        "eval",
        "grade",
        "--evals",
        path_str(&evals),
        path_str(&pass),
        path_str(&fail),
    ]);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("PASS small [hand-made]"), "{stdout}");
    assert!(stdout.contains("FAIL small [hand-made]"), "{stdout}");
    assert!(stdout.contains("rubric no-local-paths"), "{stdout}");
}

#[test]
fn grade_json_has_one_grade_per_record() {
    let (_dir, evals) = suite();
    let pass = evals.join("records/small.pass.json");
    let out = fogon(&[
        "eval",
        "grade",
        "--json",
        "--evals",
        path_str(&evals),
        path_str(&pass),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let grades: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(grades[0]["case"], "small");
    assert_eq!(grades[0]["passed"], true);
    assert_eq!(grades[0]["tokens"]["input"], 120_000);
}

#[test]
fn an_invalid_or_unreadable_record_is_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let (_suite, evals) = suite();
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "{\"version\": 1}").unwrap();
    let ghost = dir.path().join("ghost.json");
    std::fs::write(&ghost, record("ghost", "x")).unwrap();
    for record in [bad, ghost, dir.path().join("missing.json")] {
        let out = fogon(&[
            "eval",
            "grade",
            "--evals",
            path_str(&evals),
            path_str(&record),
        ]);
        assert_eq!(out.status.code(), Some(2), "{}", record.display());
        assert!(
            text(&out.stderr).contains("error: "),
            "{}",
            text(&out.stderr)
        );
        assert_eq!(out.stdout.len(), 0);
    }
}

#[test]
fn the_removed_subcommands_are_gone() {
    for sub in ["compare", "replay"] {
        let out = fogon(&["eval", sub]);
        assert_eq!(out.status.code(), Some(2), "{sub}");
    }
}
