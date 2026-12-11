use std::fmt::Write as _;

use super::*;

const SLUG: &str = "github-actions";
const TEST_A: &str = "fogon-core check::domain::verdict_tests::all_green";

#[allow(clippy::unnecessary_wraps)] // `Pull.body` is an `Option`
fn body(block: &str) -> Option<String> {
    Some(format!("Summary.\n\n```criteria\n{block}\n```\n"))
}

fn pull(body: Option<String>) -> Pull {
    Pull {
        state: "open".into(),
        merged: false,
        head_ref: "fogon/FOGO-1".into(),
        head_sha: "a".repeat(40),
        head_repo: Some("o/r".into()),
        base_ref: "develop".into(),
        base_repo: Some("o/r".into()),
        mergeable: Some(true),
        mergeable_state: Some("clean".into()),
        title: Some("Add the thing".into()),
        body,
    }
}

fn run(id: u64, name: &str, status: &str, conclusion: Option<&str>) -> CheckRun {
    CheckRun {
        id,
        name: name.into(),
        status: status.into(),
        conclusion: conclusion.map(Into::into),
        details_url: Some(format!(
            "https://github.com/o/r/actions/runs/{}/job/{id}",
            id * 10
        )),
        app_id: Some(15368),
        app_slug: Some(SLUG.into()),
    }
}

fn required() -> Vec<RequiredCheck> {
    ["test", "lint"]
        .map(|context| RequiredCheck {
            context: context.into(),
            integration_id: None,
        })
        .to_vec()
}

fn green() -> Vec<CheckRun> {
    vec![
        run(1, "test", "completed", Some("success")),
        run(2, "lint", "completed", Some("success")),
    ]
}

fn log_with(passes: &[&str]) -> String {
    let count = passes.len();
    let mut out = format!("     Starting {count} tests across 1 binaries\n");
    for pass in passes {
        let _ = writeln!(out, "        PASS [   0.012s] {pass}");
    }
    let _ = writeln!(
        out,
        "     Summary [   0.5s] {count} tests run: {count} passed, 0 skipped"
    );
    out
}

fn verdict_of(pull: &Pull, runs: &[CheckRun], done: &[&str], logs: &[LogRead<'_>]) -> Verdict {
    let done: Vec<String> = done.iter().map(|text| (*text).to_owned()).collect();
    judge(&Judging {
        repo: "o/r",
        number: 7,
        base: "develop",
        pull,
        required: &required(),
        runs,
        done_criteria: &done,
        logs,
    })
}

fn problems(verdict: &Verdict) -> Vec<&str> {
    verdict.problems.iter().map(|p| p.issue.as_str()).collect()
}

#[test]
fn all_green_with_every_criterion_covered_passes() {
    let log = log_with(&[TEST_A]);
    let pull = pull(body(&format!(
        "- ac: AC1\n  test: {TEST_A}\n- ac: AC2\n  check: lint\n- ac: DC1\n  not_run: the human tastes it"
    )));
    let verdict = verdict_of(&pull, &green(), &["CI is green"], &[LogRead::Text(&log)]);
    assert_eq!(verdict.outcome, Outcome::Pass, "{:?}", verdict.problems);
    assert_eq!(verdict.problems.len() + verdict.waiting_on.len(), 0);
    let results: Vec<Standing> = verdict.criteria.iter().map(|c| c.result).collect();
    assert_eq!(
        results,
        [Standing::Passed, Standing::Passed, Standing::NotRun]
    );
    assert_eq!(verdict.criteria[2].text.as_deref(), Some("CI is green"));
    assert_eq!(verdict.url, "https://github.com/o/r/pull/7");
}

#[test]
fn a_red_required_check_fails_even_while_another_runs() {
    let runs = vec![
        run(1, "test", "completed", Some("failure")),
        run(2, "lint", "in_progress", None),
    ];
    let pull = pull(body("- ac: AC1\n  check: lint"));
    let verdict = verdict_of(&pull, &runs, &[], &[]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(problems(&verdict), ["required check test failed"]);
    assert_eq!(verdict.checks[0].state, CheckState::Failing);
    assert_eq!(verdict.checks[1].state, CheckState::Pending);
}

#[test]
fn a_pending_or_unreported_check_is_pending_not_failed() {
    let runs = vec![run(1, "test", "queued", None)];
    let pull = pull(body("- ac: AC1\n  not_run: later"));
    let verdict = verdict_of(&pull, &runs, &[], &[]);
    assert_eq!(verdict.outcome, Outcome::Pending, "{:?}", verdict.problems);
    assert_eq!(
        verdict.waiting_on,
        ["check test is running", "check lint has not reported"]
    );
    assert_eq!(verdict.problems.len(), 0);
}

#[test]
fn a_conflict_fails_and_an_uncomputed_mergeability_waits() {
    let mut dirty = pull(body("- ac: AC1\n  not_run: x"));
    dirty.mergeable = Some(false);
    dirty.mergeable_state = Some("dirty".into());
    let verdict = verdict_of(&dirty, &green(), &[], &[]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(verdict.mergeability, Mergeability::Conflict);
    assert_eq!(problems(&verdict), ["conflict with develop"]);

    let mut unknown = pull(body("- ac: AC1\n  not_run: x"));
    unknown.mergeable = None;
    unknown.mergeable_state = Some("unknown".into());
    let verdict = verdict_of(&unknown, &green(), &[], &[]);
    assert_eq!(verdict.outcome, Outcome::Pending);
    assert_eq!(verdict.mergeability, Mergeability::Unknown);
}

#[test]
fn a_done_criterion_with_no_entry_fails_naming_it() {
    let pull = pull(body("- ac: AC1\n  check: test"));
    let verdict = verdict_of(&pull, &green(), &["CI is green", "docs updated"], &[]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(
        problems(&verdict),
        [
            "done criterion DC1 (\"CI is green\") has no evidence",
            "done criterion DC2 (\"docs updated\") has no evidence"
        ]
    );
    let missing = &verdict.criteria[1];
    assert_eq!(
        (missing.id.as_str(), missing.evidence.as_ref()),
        ("DC1", None)
    );
    assert_eq!(missing.result, Standing::Invalid);
}

#[test]
fn a_description_without_the_block_or_with_a_bad_one_fails() {
    let none = verdict_of(&pull(None), &green(), &[], &[]);
    assert_eq!(none.outcome, Outcome::Fail);
    assert_eq!(
        problems(&none),
        ["the pull request description has no `criteria` block"]
    );
    let bad = verdict_of(&pull(body("- ac: AC1\n  nope: x")), &green(), &[], &[]);
    assert_eq!(
        problems(&bad),
        ["line 2 of the `criteria` block is not understood"]
    );
    let unclosed = verdict_of(
        &pull(Some("```criteria\n- ac: AC1\n  check: test".into())),
        &green(),
        &[],
        &[],
    );
    assert_eq!(unclosed.outcome, Outcome::Fail);
}

#[test]
fn an_entry_needs_exactly_one_valid_evidence() {
    let pull = pull(body(
        "- ac: AC1\n- ac: AC2\n  test: a b\n  check: test\n- ac: AC3\n  test: no-name\n- ac: nope\n  check: test",
    ));
    let verdict = verdict_of(&pull, &green(), &[], &[]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(verdict.problems.len(), 4, "{:?}", problems(&verdict));
    assert!(
        verdict
            .criteria
            .iter()
            .all(|c| c.result == Standing::Invalid || c.result == Standing::Passed)
    );
    assert!(problems(&verdict)[0].starts_with("criterion AC1: names no evidence"));
    assert!(problems(&verdict)[3].starts_with("criterion entry 4 (`nope`): the id must be"));
}

#[test]
fn a_listed_test_that_did_not_run_or_failed_fails() {
    let log = log_with(&["fogon-core other::test"]);
    let pull = pull(body(&format!("- ac: AC1\n  test: {TEST_A}")));
    let verdict = verdict_of(&pull, &green(), &[], &[LogRead::Text(&log)]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(verdict.criteria[0].result, Standing::Missing);
    assert!(problems(&verdict)[0].contains("did not run"));

    let failed = format!(
        "     Starting 1 tests across 1 binaries\n        FAIL [   0.1s] {TEST_A}\n     Summary [ 0.1s] 1 tests run: 0 passed, 1 failed\n"
    );
    let verdict = verdict_of(&pull, &green(), &[], &[LogRead::Text(&failed)]);
    assert_eq!(verdict.criteria[0].result, Standing::Failed);
    let unreadable = verdict_of(&pull, &green(), &[], &[LogRead::Unreadable]);
    assert_eq!(unreadable.criteria[0].result, Standing::Unverified);
}

#[test]
fn a_test_criterion_waits_while_the_checks_run() {
    let runs = vec![
        run(1, "test", "completed", Some("success")),
        run(2, "lint", "in_progress", None),
    ];
    let pull = pull(body(&format!("- ac: AC1\n  test: {TEST_A}")));
    let verdict = verdict_of(&pull, &runs, &[], &[]);
    assert_eq!(verdict.outcome, Outcome::Pending);
    assert_eq!(verdict.criteria[0].result, Standing::Pending);
}

#[test]
fn a_check_that_never_reported_or_failed_is_no_evidence() {
    let pull = pull(body("- ac: AC1\n  check: nope\n- ac: AC2\n  check: test"));
    let mut runs = green();
    runs[0] = run(1, "test", "completed", Some("failure"));
    let verdict = verdict_of(&pull, &runs, &[], &[]);
    let results: Vec<Standing> = verdict.criteria.iter().map(|c| c.result).collect();
    assert_eq!(results, [Standing::Missing, Standing::Failed]);
    assert_eq!(verdict.outcome, Outcome::Fail);
}

#[test]
fn a_pull_request_that_is_closed_a_fork_or_off_base_fails() {
    let mut odd = pull(body("- ac: AC1\n  check: test"));
    odd.state = "closed".into();
    odd.head_repo = Some("x/r".into());
    odd.base_ref = "main".into();
    let verdict = verdict_of(&odd, &green(), &[], &[]);
    assert_eq!(
        problems(&verdict),
        [
            "pull request #7 is not open",
            "pull request #7 is not a branch of o/r",
            "pull request #7 targets main, not develop"
        ]
    );
}

#[test]
fn a_base_with_no_required_checks_counts_every_check_run() {
    let pull = pull(body("- ac: AC1\n  check: test"));
    let runs = vec![
        run(1, "test", "completed", Some("success")),
        run(3, "e2e", "completed", Some("failure")),
        run(2, "e2e", "completed", Some("success")),
    ];
    let verdict = judge(&Judging {
        repo: "o/r",
        number: 7,
        base: "develop",
        pull: &pull,
        required: &[],
        runs: &runs,
        done_criteria: &[],
        logs: &[],
    });
    // The newest run of `e2e` (id 3) is the failing one.
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(problems(&verdict), ["required check e2e failed"]);
    let quiet = self::pull(body("- ac: AC1\n  not_run: later"));
    let nothing = judge(&Judging {
        repo: "o/r",
        number: 7,
        base: "develop",
        pull: &quiet,
        required: &[],
        runs: &[],
        done_criteria: &[],
        logs: &[],
    });
    assert_eq!(nothing.outcome, Outcome::Pending);
}

#[test]
fn only_completed_actions_checks_give_logs_and_only_when_a_test_is_named() {
    let runs = vec![
        run(1, "test", "completed", Some("success")),
        run(2, "lint", "in_progress", None),
    ];
    assert_eq!(log_jobs(&required(), &runs), [1]);
    assert!(needs_logs(&pull(body("- ac: AC1\n  test: a b"))));
    assert!(!needs_logs(&pull(body("- ac: AC1\n  check: test"))));
    assert!(!needs_logs(&pull(None)));
}

#[test]
fn the_table_shows_checks_merge_criteria_and_what_to_fix() {
    let pull = pull(body("- ac: AC1\n  check: test"));
    let runs = vec![
        run(1, "test", "completed", Some("success")),
        run(2, "lint", "completed", Some("failure")),
    ];
    let table = verdict_of(&pull, &runs, &["CI is green"], &[]).table();
    for line in [
        "o/r#7 at aaaaaaa: Add the thing",
        "Verdict: FAIL",
        "  test  passing",
        "  lint  failing",
        "Merge: no conflict",
        "  AC1  check test  [passed]",
        "  DC1  no evidence  [invalid]",
        "  - required check lint failed: make the check pass",
    ] {
        assert!(table.contains(line), "missing {line:?} in\n{table}");
    }
}

#[test]
fn the_block_reads_quotes_comments_and_the_first_fence_only() {
    let text = "intro\n```criteria\n# a comment\n- ac: \"AC1\"\n  test: 'a b'\n\n- ac: AC2\n  not_run: later\n```\n```criteria\n- ac: AC9\n  check: x\n```";
    let entries = criteria_block(text).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].ac, "AC1");
    assert_eq!(entries[0].test.as_deref(), Some("a b"));
    assert_eq!(criteria_block("nothing"), Err(BlockError::Missing));
    assert_eq!(criteria_block("```criteria\n```"), Err(BlockError::Empty));
    let twice = criteria_block("```criteria\n- ac: AC1\n  check: a\n  check: b\n```").unwrap();
    assert!(twice[0].repeated);
}

#[test]
fn a_done_criterion_id_is_dc_and_a_number() {
    use super::criteria::valid_ac;
    assert!(valid_ac("DC1") && valid_ac("DC1234") && valid_ac("AC1") && valid_ac("ACD2"));
    assert!(!valid_ac("DC") && !valid_ac("DC12345") && !valid_ac("DCx") && !valid_ac("XX1"));
}
