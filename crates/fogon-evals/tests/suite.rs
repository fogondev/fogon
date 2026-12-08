//! The filesystem adapter on temporary directories: listing, confinement, caps and the brigade view.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::Path;

use fogon_core::evals::application::{CaseParser, SuiteSource};
use fogon_core::evals::domain::{Case, Rubric};
use fogon_evals::{FsSuite, MAX_FILE_BYTES, read_brigade, read_record};

/// A parser that accepts anything, so these tests are about files and not about YAML.
struct Lenient;

impl CaseParser for Lenient {
    fn parse_case(&self, text: &str) -> Result<Case, String> {
        Err(format!("parsed {} bytes", text.len()))
    }
    fn parse_rubric(&self, text: &str) -> Result<Rubric, String> {
        Ok(Rubric {
            version: text.trim().parse().map_err(|_| "not a number".to_owned())?,
            changelog: vec![],
            grader: None,
            criteria: vec![],
        })
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn lists_cases_records_and_scripted_agents_sorted() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("cases/b.yaml"), "x");
    write(&dir.path().join("cases/a.yaml"), "yy");
    write(&dir.path().join("cases/notes.txt"), "ignored");
    write(&dir.path().join("records/r.json"), "{}");
    write(&dir.path().join("rubric.yaml"), "3\n");
    let suite = FsSuite::new(dir.path(), Lenient);
    let cases = suite.cases().unwrap();
    let names: Vec<_> = cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(cases[0].case, Err("parsed 2 bytes".to_owned()));
    assert_eq!(suite.rubric().unwrap().version, 3);
    assert!(suite.records().unwrap()[0].record.is_err());
    assert_eq!(suite.scripted().unwrap(), Vec::<String>::new());
    assert!(suite.case("../a").unwrap_err().contains("not a case id"));
    assert_eq!(suite.case("a"), Err("parsed 2 bytes".to_owned()));
}

#[test]
fn a_missing_cases_directory_is_an_error_but_a_missing_records_directory_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let suite = FsSuite::new(dir.path(), Lenient);
    let error = suite.cases().unwrap_err().to_string();
    assert!(error.starts_with("evals: cannot read "), "{error}");
    assert_eq!(suite.records().unwrap().len(), 0);
}

#[test]
fn files_over_the_cap_and_directories_are_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let big = "x".repeat(usize::try_from(MAX_FILE_BYTES).unwrap() + 1);
    write(&dir.path().join("big.json"), &big);
    assert_eq!(
        read_record(&dir.path().join("big.json")),
        Err("file is too large".to_owned())
    );
    assert_eq!(
        read_record(dir.path()),
        Err("not a regular file".to_owned())
    );
    write(
        &dir.path().join("bad.json"),
        "{\"version\": 1, \"extra\": 1}",
    );
    assert!(
        read_record(&dir.path().join("bad.json"))
            .unwrap_err()
            .starts_with("invalid record")
    );
}

/// A symlink under `evals/` that points outside it is refused wherever it is listed or read.
#[cfg(unix)]
#[test]
fn listed_files_that_are_symlinks_out_of_the_suite_are_refused() {
    use std::os::unix::fs::symlink;

    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("secret.txt"), "7\nsecret");
    write(&outside.path().join("scripted.json"), "{}");
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("cases/ok.yaml"), "x");
    let leave = |from: &str, to: &str| {
        let from = dir.path().join(from);
        std::fs::create_dir_all(from.parent().unwrap()).unwrap();
        symlink(outside.path().join(to), from).unwrap();
    };
    leave("cases/linked.yaml", "secret.txt");
    leave("records/linked.json", "secret.txt");
    leave("rubric.yaml", "secret.txt");
    leave("scripted/linked.json", "scripted.json");
    let suite = FsSuite::new(dir.path(), Lenient);
    let left = "leaves the evals directory";

    let cases = suite.cases().unwrap();
    assert_eq!(cases[0].name, "linked");
    assert_eq!(
        cases[0].case,
        Err(left.to_owned()),
        "never parsed, never echoed"
    );
    assert_eq!(
        cases[1].case,
        Err("parsed 1 bytes".to_owned()),
        "inside is fine"
    );
    assert_eq!(
        suite.case("linked").unwrap_err(),
        format!("case linked: {left}")
    );
    assert_eq!(suite.rubric().unwrap_err(), left);
    assert_eq!(suite.records().unwrap()[0].record, Err(left.to_owned()));
    assert_eq!(suite.scripted_agent("linked").unwrap_err(), left);
}

/// A symlinked directory is as bad as a symlinked file.
#[cfg(unix)]
#[test]
fn a_listed_directory_that_is_a_symlink_out_of_the_suite_is_an_error() {
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("a.yaml"), "x");
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("cases")).unwrap();
    let error = FsSuite::new(dir.path(), Lenient)
        .cases()
        .unwrap_err()
        .to_string();
    assert!(error.contains("leaves the evals directory"), "{error}");
}

#[test]
fn scripted_agents_are_read_and_validated_by_shape() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("scripted/a.json"),
        r#"{"version": 1, "case": "a", "steps": [{"sleep_ms": 1}]}"#,
    );
    write(
        &dir.path().join("scripted/b.json"),
        r#"{"version": 1, "case": "b", "steps": [{"exec": 1}]}"#,
    );
    let suite = FsSuite::new(dir.path(), Lenient);
    assert_eq!(suite.scripted().unwrap(), ["a", "b"]);
    assert_eq!(suite.scripted_agent("a").unwrap().steps.len(), 1);
    let bad = suite.scripted_agent("b").unwrap_err();
    assert!(bad.starts_with("invalid scripted agent"), "{bad}");
    assert!(
        suite
            .scripted_agent("../a")
            .unwrap_err()
            .contains("not a case id")
    );
    assert!(suite.scripted_agent("missing").is_err());
}

#[test]
fn reads_the_role_pack_and_the_workflow() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("roles/dev/ROLE.md"), "x");
    write(&dir.path().join("roles/stray/NOTES.md"), "x");
    write(
        &dir.path().join("wf.json"),
        r#"{"steps": [{"status_key": "todo"}, {"status_key": "in_dev", "handler": "dev"}]}"#,
    );
    let view = read_brigade(&dir.path().join("roles"), &dir.path().join("wf.json")).unwrap();
    assert_eq!(view.roles.iter().collect::<Vec<_>>(), ["dev"]);
    assert_eq!(view.statuses.len(), 2);
    assert!(view.handled["dev"].contains("in_dev"));
    let missing = read_brigade(&dir.path().join("nope"), &dir.path().join("wf.json"));
    assert!(missing.unwrap_err().contains("nope"));
    write(&dir.path().join("bad.json"), "[]");
    let bad = read_brigade(&dir.path().join("roles"), &dir.path().join("bad.json"));
    assert!(bad.unwrap_err().contains("invalid workflow"));
}
