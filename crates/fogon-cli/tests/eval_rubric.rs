//! The rubric in `fogon eval grade`, `fogon eval compare` and the terminal safety of what they
//! print, as a user runs them. Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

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

fn edit(path: &Path, from: &str, to: &str) {
    let old = std::fs::read_to_string(path).unwrap();
    assert!(old.contains(from), "{from} in {}", path.display());
    std::fs::write(path, old.replace(from, to)).unwrap();
}

/// A writable copy of the committed suite.
fn suite_copy() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let evals = dir.path().join("evals");
    copy_dir(&root().join("evals"), &evals);
    (dir, evals)
}

fn check(evals: &Path) -> Output {
    let roles = root().join("roles");
    let workflow = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/eval-brigade.json");
    run(&[
        "eval",
        "check",
        "--evals",
        s(evals),
        "--roles",
        s(&roles),
        "--workflow",
        s(&workflow),
    ])
}

/// Two directories of records: the given committed records, copied.
fn sides(baseline: &[&str], candidate: &[&str]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let mut made = Vec::new();
    for (name, records) in [("base", baseline), ("cand", candidate)] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        for record in records {
            std::fs::copy(root().join("evals/records").join(record), path.join(record)).unwrap();
        }
        made.push(path);
    }
    let cand = made.pop().unwrap();
    let base = made.pop().unwrap();
    (dir, base, cand)
}

fn compare(base: &Path, cand: &Path) -> Output {
    let evals = root().join("evals");
    run(&["eval", "compare", s(base), s(cand), "--evals", s(&evals)])
}

#[test]
fn ac8_check_rejects_bad_criteria() {
    for (from, to, expected) in [
        (
            "check: header_valid",
            "check: shout",
            "criterion header-valid: unknown check shout",
        ),
        (
            "check: header_valid",
            "check: header_valid\n    params: {max: 3}",
            "takes no param max",
        ),
        (
            "check: header_valid",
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
            "    check: header_valid",
            "    check: header_valid\n    judge: \"is it clear?\"\n    pass_when: \"yes\"",
            "has both check and judge",
        ),
        ("max: 600", "max: 600, extra: 1", "extra"),
    ] {
        let (_dir, evals) = suite_copy();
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
fn ac10_grade_reports_rubric_failures_per_message_and_fails() {
    let record = root().join("evals/records/architect-spec-no-decision.fail.json");
    let evals = root().join("evals");
    let out = run(&["eval", "grade", "--evals", s(&evals), s(&record)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stdout).contains("  rubric header-valid (message 0): no header"),
        "{}",
        text(&out.stdout)
    );
}

#[test]
fn ac10_a_rubric_failure_alone_fails_the_record() {
    let (dir, evals) = suite_copy();
    let record = dir.path().join("r.json");
    std::fs::copy(evals.join("records/real-cos-handoff.pass.json"), &record).unwrap();
    edit(&record, "Please write", "See /Users/x/file. Please write");
    let out = run(&["eval", "grade", "--evals", s(&evals), s(&record)]);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.starts_with("FAIL cos-new-request"), "{stdout}");
    assert!(stdout.contains("rubric no-local-paths"), "{stdout}");
}

#[test]
fn ac11_compare_refuses_sides_that_differ_in_a_suite_input() {
    for (from, to, field) in [
        (
            "\"case_blob\": \"hand-made\"",
            "\"case_blob\": \"other\"",
            "case_blob",
        ),
        (
            "\"fixture_tree\": \"hand-made\"",
            "\"fixture_tree\": \"other\"",
            "fixture_tree",
        ),
        (
            "\"brief_version\": 1",
            "\"brief_version\": 2",
            "brief_version",
        ),
        (
            "\"rubric_version\": 1",
            "\"rubric_version\": 2",
            "rubric_version",
        ),
        (
            "\"runner\": \"scripted\"",
            "\"runner\": \"claude\"",
            "runner",
        ),
        ("\"provider\": null", "\"provider\": \"claude\"", "provider"),
    ] {
        let (_dir, base, cand) = sides(
            &["cos-new-request.pass.json"],
            &["cos-new-request.pass.json"],
        );
        edit(&cand.join("cos-new-request.pass.json"), from, to);
        let out = compare(&base, &cand);
        assert_eq!(out.status.code(), Some(2), "{field}");
        assert!(
            text(&out.stderr).contains(&format!("differ in {field} ")),
            "{}",
            text(&out.stderr)
        );
        assert_eq!(out.stdout.len(), 0);
    }
}

#[test]
fn ac11_compare_lists_the_brigade_inputs_under_test() {
    let (_dir, base, cand) = sides(
        &["cos-new-request.pass.json"],
        &["cos-new-request.pass.json"],
    );
    let file = cand.join("cos-new-request.pass.json");
    edit(
        &file,
        "\"roles\": {}",
        "\"roles\": {\"chief-of-staff\": \"abc\"}",
    );
    edit(
        &file,
        "\"workflow\": \"hand-made\"",
        "\"workflow\": \"def\"",
    );
    let out = compare(&base, &cand);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("under test: roles/chief-of-staff, workflow"),
        "{stdout}"
    );
}

#[test]
fn ac12_compare_with_one_record_per_side_is_too_few_samples_not_a_regression() {
    let (_dir, base, cand) = sides(
        &["cos-new-request.pass.json"],
        &["cos-new-request.fail.json"],
    );
    let out = compare(&base, &cand);
    let stdout = text(&out.stdout);
    // 1/1 -> 0/1 with one case and one record each concludes nothing: exit 0, not a regression.
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("cos-new-request: pass 1/1 -> 0/1 (within noise)"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "pass rate: baseline 1/1 = 100.0% [20.7%, 100.0%] -> candidate 0/1 = 0.0% [0.0%, 79.3%]"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains(": tie (too few samples: 1 cases, 1 runs per side)"),
        "{stdout}"
    );
    assert!(stdout.contains("regressions: 0"), "{stdout}");
    assert!(stdout.contains("single sample"), "{stdout}");
}

#[test]
fn ac12_compare_prints_medians_and_deltas_and_no_improvement_from_too_few_samples() {
    let (_dir, base, cand) = sides(
        &["cos-new-request.fail.json", "cos-new-request.pass.json"],
        &["cos-new-request.pass.json"],
    );
    let out = compare(&base, &cand);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("pass 1/2 -> 1/1 (within noise)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("tie (too few samples: 1 cases, 1 runs per side)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("median tokens: 1068000 -> 1068000 (+0%)"),
        "{stdout}"
    );
    assert!(stdout.contains("improvements: 0"), "{stdout}");
    assert!(!stdout.contains("single sample"), "{stdout}");
}

/// Records copied under distinct names: `(committed record, name in the side directory)`.
fn runs(
    baseline: &[(&str, &str)],
    candidate: &[(&str, &str)],
) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let mut made = Vec::new();
    for (name, records) in [("base", baseline), ("cand", candidate)] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        for (record, copy) in records {
            std::fs::copy(root().join("evals/records").join(record), path.join(copy)).unwrap();
        }
        made.push(path);
    }
    let cand = made.pop().unwrap();
    let base = made.pop().unwrap();
    (dir, base, cand)
}

const CASES: [&str; 3] = [
    "cos-new-request",
    "ciso-approves-safe-design",
    "devops-infra-task",
];

#[test]
fn compare_of_equal_sides_is_a_tie_within_noise_and_exit_0() {
    let pass: Vec<(String, String)> = CASES
        .iter()
        .map(|c| (format!("{c}.pass.json"), format!("{c}.json")))
        .collect();
    let refs: Vec<(&str, &str)> = pass.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let (_dir, base, cand) = runs(&refs, &refs);
    let out = compare(&base, &cand);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("pass rate: baseline 3/3 = 100.0%"),
        "{stdout}"
    );
    assert!(
        stdout.contains("tie (too few samples: 3 cases, 1 runs per side)"),
        "{stdout}"
    );
    assert!(stdout.contains("regressions: 0"), "{stdout}");
    assert!(stdout.contains("improvements: 0"), "{stdout}");
    assert!(!stdout.contains("cases with fewer passes"), "{stdout}");
}

#[test]
fn compare_calls_two_cases_of_two_runs_that_all_fail_worse_and_exits_1() {
    let side = |kind: &str| -> Vec<(String, String)> {
        CASES[..2]
            .iter()
            .flat_map(|c| {
                (0..2).map(move |i| (format!("{c}.{kind}.json"), format!("{c}.{i}.json")))
            })
            .collect()
    };
    let (b, c) = (side("pass"), side("fail"));
    let b: Vec<(&str, &str)> = b.iter().map(|(a, n)| (a.as_str(), n.as_str())).collect();
    let c: Vec<(&str, &str)> = c.iter().map(|(a, n)| (a.as_str(), n.as_str())).collect();
    let (_dir, base, cand) = runs(&b, &c);
    let out = compare(&base, &cand);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("pass rate: baseline 4/4 = 100.0%"),
        "{stdout}"
    );
    assert!(stdout.contains("points: worse"), "{stdout}");
    assert!(stdout.contains("regressions: 1"), "{stdout}");
}

#[test]
fn compare_lists_a_case_with_fewer_passes_as_within_noise_without_a_regression() {
    // case 0: three passes -> two passes and a fail; the other cases pass on both sides.
    let first = CASES[0];
    let pass = |c: &str, i: u8| (format!("{c}.pass.json"), format!("{c}.{i}.json"));
    let fail = |c: &str, i: u8| (format!("{c}.fail.json"), format!("{c}.{i}.json"));
    let mut base: Vec<(String, String)> = (0..3).map(|i| pass(first, i)).collect();
    let mut cand: Vec<(String, String)> = vec![pass(first, 0), pass(first, 1), fail(first, 2)];
    for c in &CASES[1..] {
        base.push(pass(c, 0));
        cand.push(pass(c, 0));
    }
    let view = |v: &[(String, String)]| -> Vec<(String, String)> { v.to_vec() };
    let (b, c) = (view(&base), view(&cand));
    let b: Vec<(&str, &str)> = b.iter().map(|(a, n)| (a.as_str(), n.as_str())).collect();
    let c: Vec<(&str, &str)> = c.iter().map(|(a, n)| (a.as_str(), n.as_str())).collect();
    let (_dir, base, cand) = runs(&b, &c);
    let out = compare(&base, &cand);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("cos-new-request: pass 3/3 -> 2/3 (within noise)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("cases with fewer passes (within noise unless marked):"),
        "{stdout}"
    );
    assert!(stdout.contains("regressions: 0"), "{stdout}");
}

#[test]
fn compare_with_an_unreadable_directory_is_exit_2() {
    let (_dir, base, _cand) = sides(&["cos-new-request.pass.json"], &[]);
    let out = compare(&base, Path::new("/nonexistent-records"));
    assert_eq!(out.status.code(), Some(2));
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
fn s1_record_derived_strings_never_reach_the_terminal_raw() {
    let (dir, evals) = suite_copy();
    // ESC, CR, NEL, bidi override and isolate, and a tag character (a surrogate pair in JSON).
    let hostile = "x\\u001b[31m\\r\\u0085\\u202e\\u2067\\udb40\\udc41y";
    let label = dir.path().join("label.json");
    std::fs::copy(evals.join("records/cos-new-request.fail.json"), &label).unwrap();
    edit(
        &label,
        "\"label\": \"hand-made\"",
        &format!("\"label\": \"{hostile}\""),
    );
    let case = dir.path().join("case.json");
    std::fs::copy(evals.join("records/cos-new-request.pass.json"), &case).unwrap();
    edit(
        &case,
        "\"case\": \"cos-new-request\"",
        &format!("\"case\": \"{hostile}\""),
    );
    let field = dir.path().join("field.json");
    std::fs::write(&field, format!("{{\"{hostile}\": 1}}")).unwrap();
    for (record, code) in [(&label, 1), (&case, 2), (&field, 2)] {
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
fn s1_hostile_changed_path_and_metadata_value_are_escaped_and_valid_json() {
    let (dir, evals) = suite_copy();
    // A tag character (U+E0041, a surrogate pair in JSON), a bidi override and ESC.
    let hostile = "p\\udb40\\udc41\\u202e\\u001bq";
    let record = dir.path().join("hostile.json");
    std::fs::copy(
        evals.join("records/developer-small-feature.fail.json"),
        &record,
    )
    .unwrap();
    edit(
        &record,
        "\"changed\": [\"src/lib.rs\"",
        &format!("\"changed\": [\"{hostile}\", \"src/lib.rs\""),
    );
    edit(
        &record,
        "\"metadata\": {}",
        &format!("\"metadata\": {{\"k\": \"{hostile}\"}}"),
    );
    for json in [false, true] {
        let mut args = vec!["eval", "grade", "--evals", s(&evals)];
        if json {
            args.push("--json");
        }
        args.push(s(&record));
        let out = run(&args);
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert_clean(&out);
        if json {
            let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            // The character is not lost: it is in the data, written out as an escape.
            assert!(
                parsed.to_string().contains("u{e0041}"),
                "the tag character is kept as data: {parsed}"
            );
        }
    }
}

#[test]
fn s1_compare_output_is_clean_too() {
    let (_dir, base, cand) = sides(
        &["cos-new-request.pass.json"],
        &["cos-new-request.pass.json"],
    );
    edit(
        &cand.join("cos-new-request.pass.json"),
        "\"roles\": {}",
        "\"roles\": {\"a\\u202eb\": \"x\"}",
    );
    let out = compare(&base, &cand);
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out.stdout).contains("roles/a?b"));
    assert_clean(&out);
}

#[test]
fn s2_check_output_drops_format_characters_too() {
    let (_dir, evals) = suite_copy();
    edit(
        &evals.join("cases/cos-new-request.yaml"),
        "id: cos-new-request",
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

fn record_with_calls(dir: &Path, name: &str, turns: u32, calls: &str) -> PathBuf {
    let record = dir.join(name);
    std::fs::copy(
        root().join("evals/records/cos-new-request.pass.json"),
        &record,
    )
    .unwrap();
    edit(
        &record,
        "\"num_turns\": 4,",
        &format!("\"num_turns\": {turns}, {calls}"),
    );
    record
}

#[test]
fn grade_lists_the_tool_calls_the_record_keeps_and_nothing_for_an_older_record() {
    let evals = root().join("evals");
    let dir = tempfile::tempdir().unwrap();
    let with = record_with_calls(
        dir.path(),
        "with.json",
        4,
        "\"tool_calls\": [\"Read\", \"Bash: fogon handoff\"], \"tool_calls_omitted\": 3,",
    );
    let stdout = text(&run(&["eval", "grade", "--evals", s(&evals), s(&with)]).stdout);
    for line in [
        "  turns: 4, time: 0 ms",
        "  tool calls (5):",
        "    1. Read",
        "    2. Bash: fogon handoff",
        "    ... and 3 more",
    ] {
        assert!(stdout.contains(line), "{line} in {stdout}");
    }
    let old = root().join("evals/records/cos-new-request.pass.json");
    let stdout = text(&run(&["eval", "grade", "--evals", s(&evals), s(&old)]).stdout);
    assert!(stdout.contains("  turns: 4, time: 0 ms"), "{stdout}");
    assert!(!stdout.contains("tool calls"), "{stdout}");
}

#[test]
fn compare_prints_the_median_turns_of_each_side_next_to_the_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let (base, cand) = (dir.path().join("base"), dir.path().join("cand"));
    std::fs::create_dir_all(&base).unwrap();
    std::fs::create_dir_all(&cand).unwrap();
    record_with_calls(&base, "r.json", 10, "");
    record_with_calls(&cand, "r.json", 15, "");
    let stdout = text(&compare(&base, &cand).stdout);
    assert!(
        stdout.contains("  median turns: 10 -> 15 (+50%)"),
        "{stdout}"
    );
    let tokens = stdout.find("median tokens").unwrap();
    assert!(stdout.find("median turns").unwrap() > tokens, "{stdout}");
}
