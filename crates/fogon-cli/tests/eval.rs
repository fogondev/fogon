//! `fogon eval check` and `fogon eval grade` as a user runs them, on the committed suite and on
//! broken copies of it. Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const ROLES: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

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

fn check(evals: &Path) -> (Option<i32>, String, String) {
    let roles = root().join("roles");
    let workflow = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/eval-brigade.json");
    let out = fogon(&[
        "eval",
        "check",
        "--evals",
        path_str(evals),
        "--roles",
        path_str(&roles),
        "--workflow",
        path_str(&workflow),
    ]);
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A writable copy of the committed suite.
fn suite_copy() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let evals = dir.path().join("evals");
    copy_dir(&root().join("evals"), &evals);
    (dir, evals)
}

fn edit(path: &Path, from: &str, to: &str) {
    let old = std::fs::read_to_string(path).unwrap();
    assert!(old.contains(from), "{from} in {}", path.display());
    std::fs::write(path, old.replace(from, to)).unwrap();
}

/// Breaks a copy of the suite and returns what `check` says.
fn broken(mutate: impl FnOnce(&Path)) -> (Option<i32>, String, String) {
    let (_dir, evals) = suite_copy();
    mutate(&evals);
    check(&evals)
}

#[test]
fn ac1_the_committed_suite_is_valid() {
    let (code, out, err) = check(&root().join("evals"));
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "evals: ok (18 cases, rubric v2, 41 records, 18 scripted)\n"
    );
}

/// `(what is broken, text to find in the case file, replacement, what check must say)`.
const CASE_EDITS: [(&str, &str, &str, &str); 8] = [
    (
        "unknown field",
        "role: chief-of-staff",
        "role: chief-of-staff\nsurprise: 1",
        "cases/cos-new-request: ",
    ),
    (
        "id differs",
        "id: cos-new-request",
        "id: other",
        "id other differs from the file name",
    ),
    (
        "dot dot",
        "description_file: description.md",
        "description_file: ../cos-new-request/description.md",
        "is not a relative path inside the suite",
    ),
    (
        "absolute path",
        "description_file: description.md",
        "description_file: /etc/hosts",
        "is not a relative path inside the suite",
    ),
    (
        "role missing",
        "role: chief-of-staff",
        "role: cook",
        "role cook is not in the role pack",
    ),
    (
        "status not handled",
        "status: todo",
        "status: in_dev",
        "role chief-of-staff does not handle status in_dev",
    ),
    (
        "expected status unknown",
        "status: spec_ready",
        "status: nowhere",
        "status nowhere is not in the workflow",
    ),
    (
        "unknown fixture",
        "fixture: kitchen-timer",
        "fixture: nowhere",
        "fixture nowhere: not found",
    ),
];

#[test]
fn ac2_each_problem_in_a_case_is_reported_with_exit_1() {
    for (name, from, to, expected) in CASE_EDITS {
        let (code, out, err) = broken(|evals| {
            edit(&evals.join("cases/cos-new-request.yaml"), from, to);
        });
        assert_eq!(code, Some(1), "{name}: {out}{err}");
        assert!(err.contains(expected), "{name}: {err}");
        assert_eq!(out, "", "{name}");
    }
}

#[test]
fn ac2_a_missing_file_and_a_bad_record_are_reported() {
    let (code, _out, err) = broken(|evals| {
        std::fs::remove_file(evals.join("cases/cos-new-request/description.md")).unwrap();
    });
    assert_eq!(code, Some(1));
    assert!(
        err.contains("description_file description.md: not found"),
        "{err}"
    );

    let (code, _out, err) = broken(|evals| {
        let record = evals.join("records/cos-new-request.pass.json");
        edit(
            &record,
            "\"case\": \"cos-new-request\"",
            "\"case\": \"ghost\"",
        );
    });
    assert_eq!(code, Some(1));
    assert!(
        err.contains("records/cos-new-request.pass: names the missing case ghost"),
        "{err}"
    );

    let (code, _out, err) = broken(|evals| {
        std::fs::write(evals.join("records/bad.json"), "{}").unwrap();
    });
    assert_eq!(code, Some(1));
    assert!(err.contains("records/bad: invalid record"), "{err}");
}

#[cfg(unix)]
#[test]
fn ac2_a_symlink_leaving_the_suite_is_reported() {
    let (dir, evals) = suite_copy();
    let outside = dir.path().join("secret.md");
    std::fs::write(&outside, "outside").unwrap();
    let file = evals.join("cases/cos-new-request/description.md");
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

fn records() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root().join("evals/records"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    found.sort();
    found
}

#[test]
fn ac5_ac6_every_committed_record_grades_to_its_golden() {
    let evals = root().join("evals");
    assert_eq!(records().len(), 41);
    for record in records() {
        let name = record.file_name().unwrap().to_str().unwrap().to_owned();
        let out = fogon(&[
            "eval",
            "grade",
            "--json",
            "--evals",
            path_str(&evals),
            path_str(&record),
        ]);
        let golden = std::fs::read_to_string(evals.join("expected").join(&name)).unwrap();
        let expected: Value = serde_json::from_str(&golden).unwrap();
        let mut got: Value = serde_json::from_slice(&out.stdout).unwrap();
        for grade in got.as_array_mut().unwrap() {
            grade["duration_ms"] = 0.into();
        }
        assert_eq!(got, expected, "{name}");
        let passes = name.ends_with(".pass.json");
        assert_eq!(out.status.code(), Some(i32::from(!passes)), "{name}");
        assert_eq!(expected[0]["passed"], passes, "{name}");
    }
}

#[test]
fn grade_prints_a_readable_report_and_exit_1_when_any_fails() {
    let evals = root().join("evals");
    let pass = evals.join("records/cos-new-request.pass.json");
    let fail = evals.join("records/developer-small-feature.fail.json");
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
    assert!(
        stdout.contains("PASS cos-new-request [hand-made]"),
        "{stdout}"
    );
    assert!(stdout.contains("cost: $0.510000 (estimated)"), "{stdout}");
    assert!(stdout.contains("FAIL developer-small-feature"), "{stdout}");
    assert!(
        stdout.contains("  status: observed \"in_dev\", expected \"integration\""),
        "{stdout}"
    );
}

#[test]
fn ac6_an_invalid_or_unreadable_record_is_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let evals = root().join("evals");
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "{\"version\": 1}").unwrap();
    let ghost = dir.path().join("ghost.json");
    let pass = std::fs::read_to_string(evals.join("records/cos-new-request.pass.json")).unwrap();
    let renamed = pass.replace("\"case\": \"cos-new-request\"", "\"case\": \"ghost\"");
    std::fs::write(&ghost, renamed).unwrap();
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
fn ac7_a_subscription_provider_shows_tokens_only() {
    let dir = tempfile::tempdir().unwrap();
    let factory = dir.path().join("factory.yaml");
    let mut yaml = String::from(
        "orchestrator:\n  type: multica\n  url: https://multica.example.test\n  token: ${MULTICA_API_TOKEN}\n  workspace: ws\nproviders:\n  - id: claude-code\n    billing: subscription\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nmemory:\n  repo: https://github.com/fogondev/brigade-memory\nagents:\n",
    );
    for role in ROLES {
        write!(
            yaml,
            "  - name: {role}\n    role: {role}\n    provider: claude-code\n    runtime: local\n"
        )
        .unwrap();
    }
    yaml.push_str("projects:\n  - name: fogon\n    integration_gate: devops\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\n    team:\n");
    for role in ROLES {
        writeln!(yaml, "      - {role}").unwrap();
    }
    yaml.push_str("human:\n  language: es\n");
    std::fs::write(&factory, yaml).unwrap();
    let evals = root().join("evals");
    let record = evals.join("records/cos-new-request.pass.json");
    let out = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args([
            "eval",
            "grade",
            "--json",
            "--evals",
            path_str(&evals),
            "--factory",
            path_str(&factory),
            path_str(&record),
        ])
        .env("MULTICA_API_TOKEN", "mul_not_a_real_token")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let grades: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        grades[0]["cost"],
        serde_json::json!({"micro_usd": null, "basis": "tokens only"})
    );
    assert_eq!(grades[0]["tokens"]["input"], 120_000);
}
