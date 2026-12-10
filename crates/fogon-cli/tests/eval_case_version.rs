//! `fogon eval compare` warns when a record ran a different version of its case than the one it is graded against:
//! the numbers are then not the ones the run produced. Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn current_blob() -> String {
    let out = Command::new("git")
        .arg("hash-object")
        .arg(root().join("evals/cases/qa-writes-tests-only.yaml"))
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Two sides of 2 records each of the QA case, carrying the given case blobs.
fn sides(base_blob: &str, candidate_blob: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let record =
        std::fs::read_to_string(root().join("evals/records/qa-writes-tests-only.pass.json"))
            .unwrap();
    let mut made = Vec::new();
    for (name, blob) in [("base", base_blob), ("cand", candidate_blob)] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&record).unwrap();
        value["inputs"]["case_blob"] = serde_json::Value::String(blob.to_owned());
        for i in 0..2 {
            std::fs::write(path.join(format!("{i}.json")), value.to_string()).unwrap();
        }
        made.push(path);
    }
    let cand = made.pop().unwrap();
    let base = made.pop().unwrap();
    (dir, base, cand)
}

fn compare(base: &Path, cand: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["eval", "compare"])
        .arg(base)
        .arg(cand)
        .arg("--evals")
        .arg(root().join("evals"))
        .output()
        .unwrap()
}

const OLD: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn records_of_the_current_case_version_get_no_warning() {
    let blob = current_blob();
    let (_dir, base, cand) = sides(&blob, &blob);
    let out = compare(&base, &cand);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stdout.contains("WARNING"), "{stdout}");
    assert!(!stderr.contains("WARNING"), "{stderr}");
    assert_eq!(out.status.code(), Some(0), "{stderr}");
}

#[test]
fn records_of_another_case_version_are_named_at_the_top_of_the_report_and_on_stderr() {
    // Both sides ran the same old version (compare already refuses sides that ran different ones).
    let (_dir, base, cand) = sides(OLD, OLD);
    let out = compare(&base, &cand);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let first = stdout.lines().next().unwrap_or_default();
    assert!(
        first.starts_with("WARNING: 4 of 4 records ran another version of their case"),
        "{stdout}"
    );
    assert!(stdout.contains("qa-writes-tests-only"), "{stdout}");
    assert!(stdout.contains("--evals"), "{stdout}");
    assert!(
        stderr.contains("WARNING: 4 of 4 records ran another version of their case"),
        "{stderr}"
    );
    // The warning informs; the exit code keeps its rule (1 only when the aggregate is worse).
    assert_eq!(out.status.code(), Some(0), "{stderr}");
}
