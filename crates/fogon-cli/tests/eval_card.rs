//! `fogon eval compare --card`: the card's rule applied to two sets of records, as a user runs it.
//! Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Two directories of records of the QA case: `n` copies of the committed `<kind>` record each.
fn sides(baseline: &str, candidate: &str, n: usize) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let mut made = Vec::new();
    for (name, kind) in [("base", baseline), ("cand", candidate)] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        let record = root().join(format!("evals/records/qa-writes-tests-only.{kind}.json"));
        for i in 0..n {
            std::fs::copy(&record, path.join(format!("{i}.json"))).unwrap();
        }
        made.push(path);
    }
    let cand = made.pop().unwrap();
    let base = made.pop().unwrap();
    (dir, base, cand)
}

fn write_card(dir: &Path, block: Option<&str>) -> PathBuf {
    let rule = block.map_or(String::new(), |b| format!("\n```yaml\n{b}\n```\n"));
    let path = dir.join("E-009-example.md");
    std::fs::write(
        &path,
        format!(
            "# E-009: an example\n\n- **Decision:** kept, by the rule\n\n## Change\n\nThe QA role writes tests only.\n\n\
             ## Hypothesis\n\n\"With this, QA passes more runs.\"\n\n## Decision rule\n\nKept when it passes more.\n{rule}\n## Result\n\nnone\n"
        ),
    )
    .unwrap();
    path
}

fn compare(base: &Path, cand: &Path, file: Option<&Path>) -> Output {
    let evals = root().join("evals");
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command.args(["eval", "compare"]).arg(base).arg(cand);
    command.arg("--evals").arg(evals);
    if let Some(file) = file {
        command.arg("--card").arg(file);
    }
    command.output().unwrap()
}

#[test]
fn a_failed_guard_keeps_the_baseline_and_shows_the_header_the_lines_and_the_cards_decision() {
    let (dir, base, cand) = sides("fail", "pass", 8);
    let file = write_card(
        dir.path(),
        Some(
            "fogon: experiment-rule\nmain: {metric: passes, not: lower, label: case passes}\nguards:\n  - {metric: failures, criterion: header-valid, fewer: true}",
        ),
    );
    let out = compare(&base, &cand, Some(&file));
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], "E-009: an example");
    assert_eq!(
        lines[1],
        "Baseline:  roles/ as on develop (the production pack)"
    );
    assert_eq!(lines[2], "Candidate: The QA role writes tests only.");
    assert_eq!(lines[3], "Question:  With this, QA passes more runs.");
    assert!(
        stdout.contains("VERDICT BY THE CARD'S RULE: keep the baseline"),
        "{stdout}"
    );
    assert!(
        stdout.contains("\u{2713} main metric  case passes 0/8 -> 8/8"),
        "{stdout}"
    );
    assert!(
        stdout.contains("\u{2717} guard        runs failing header-valid 0/8 -> 0/8"),
        "{stdout}"
    );
    assert!(
        stdout.contains("-> one guard failed, so the rule keeps the baseline"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Card decision: kept, by the rule"),
        "{stdout}"
    );
    assert!(
        stdout.contains("qa-writes-tests-only  candidate better (pass 0/8 -> 8/8"),
        "{stdout}"
    );
    assert!(stdout.contains("A test-suite sub-issue"), "{stdout}");
    let details = stdout
        .split("\nDetails\n")
        .nth(1)
        .expect("a Details section");
    assert!(details.contains("pass rate: baseline 0/8"), "{stdout}");
    assert!(details.contains("regressions: 0"), "{stdout}");
}

#[test]
fn every_check_holding_keeps_the_candidate() {
    let (dir, base, cand) = sides("fail", "pass", 8);
    let file = write_card(
        dir.path(),
        Some(
            "fogon: experiment-rule\nmain: {metric: passes, not: lower}\nguards:\n  - {metric: pass_rate, not: worse}",
        ),
    );
    let stdout = text(&compare(&base, &cand, Some(&file)).stdout);
    assert!(
        stdout.contains("VERDICT BY THE CARD'S RULE: keep the candidate"),
        "{stdout}"
    );
    assert!(stdout.contains("every check holds"), "{stdout}");
}

#[test]
fn a_card_without_a_rule_block_still_gets_the_header_and_the_per_case_lines() {
    let (dir, base, cand) = sides("pass", "pass", 2);
    let file = write_card(dir.path(), None);
    let out = compare(&base, &cand, Some(&file));
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.starts_with("E-009: an example\n"), "{stdout}");
    assert!(
        stdout.contains("VERDICT BY THE CARD'S RULE: no machine-readable rule in the card"),
        "{stdout}"
    );
    assert!(
        stdout.contains("qa-writes-tests-only  tie (pass 2/2 -> 2/2)"),
        "{stdout}"
    );
}

#[test]
fn a_malformed_rule_is_exit_2_naming_the_card_and_the_field() {
    let (dir, base, cand) = sides("pass", "pass", 2);
    let file = write_card(
        dir.path(),
        Some("fogon: experiment-rule\nmain: {metric: speed, at_most: 1}"),
    );
    let out = compare(&base, &cand, Some(&file));
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("E-009-example.md"), "{stderr}");
    assert!(
        stderr.contains("field `main.metric` is unknown"),
        "{stderr}"
    );
    assert_eq!(text(&out.stdout), "");
}

#[test]
fn a_missing_card_is_exit_2() {
    let (dir, base, cand) = sides("pass", "pass", 2);
    let out = compare(&base, &cand, Some(&dir.path().join("nope.md")));
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("nope.md"));
}

#[test]
fn without_a_card_the_report_names_the_sides_and_has_no_verdict() {
    let (_dir, base, cand) = sides("fail", "pass", 8);
    let out = compare(&base, &cand, None);
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains(&format!("Baseline:  {}", base.display())),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("Candidate: {}", cand.display())),
        "{stdout}"
    );
    assert!(!stdout.contains("VERDICT"), "{stdout}");
    assert!(
        stdout.contains("Per case (what it tests -> who did better)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("\nDetails\nqa-writes-tests-only: pass 0/8 -> 8/8"),
        "{stdout}"
    );
}

#[test]
fn the_card_never_changes_the_exit_code_of_a_worse_aggregate() {
    let (dir, base, cand) = sides("pass", "fail", 2);
    // a one-case comparison is too thin to be worse: add a second case of two runs per side
    for (side, kind) in [(&base, "pass"), (&cand, "fail")] {
        let record = root().join(format!(
            "evals/records/ciso-approves-safe-design.{kind}.json"
        ));
        for i in 0..2 {
            std::fs::copy(&record, side.join(format!("c{i}.json"))).unwrap();
        }
    }
    let file = write_card(
        dir.path(),
        Some("fogon: experiment-rule\nmain: {metric: passes, not: lower}"),
    );
    let out = compare(&base, &cand, Some(&file));
    let stdout = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("keep the baseline"), "{stdout}");
    assert!(stdout.contains("regressions: 1"), "{stdout}");
}
