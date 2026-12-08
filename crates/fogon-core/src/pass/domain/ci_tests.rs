//! `AC35a`: the CI roll-up.

use super::*;
use crate::workflow::domain::ci_gate::CheckRun;

fn run(id: u64, app: u64, name: &str, status: &str, conclusion: Option<&str>) -> CheckRun {
    CheckRun {
        id,
        name: name.into(),
        status: status.into(),
        conclusion: conclusion.map(Into::into),
        details_url: None,
        app_id: Some(app),
        app_slug: None,
    }
}

#[test]
fn no_runs_is_none() {
    assert_eq!(ci_rollup(&[]), Ci::None);
}

#[test]
fn a_running_check_makes_it_pending() {
    let runs = [
        run(1, 1, "a", "in_progress", None),
        run(2, 1, "b", "completed", Some("success")),
    ];
    assert_eq!(ci_rollup(&runs), Ci::Pending);
}

#[test]
fn a_failure_wins_over_a_running_check() {
    let runs = [
        run(1, 1, "a", "completed", Some("failure")),
        run(2, 1, "b", "in_progress", None),
    ];
    assert_eq!(ci_rollup(&runs), Ci::Failing);
}

#[test]
fn success_neutral_and_skipped_pass() {
    let runs = [
        run(1, 1, "a", "completed", Some("success")),
        run(2, 1, "b", "completed", Some("neutral")),
        run(3, 1, "c", "completed", Some("skipped")),
    ];
    assert_eq!(ci_rollup(&runs), Ci::Passing);
}

#[test]
fn every_other_conclusion_fails() {
    for conclusion in [
        Some("failure"),
        Some("cancelled"),
        Some("timed_out"),
        Some("action_required"),
        Some("stale"),
        None,
    ] {
        let runs = [run(1, 1, "a", "completed", conclusion)];
        assert_eq!(ci_rollup(&runs), Ci::Failing, "{conclusion:?}");
    }
}

#[test]
fn a_rerun_by_the_same_app_replaces_the_failure() {
    let runs = [
        run(1, 1, "test", "completed", Some("failure")),
        run(2, 1, "test", "completed", Some("success")),
    ];
    assert_eq!(ci_rollup(&runs), Ci::Passing);
    let reversed = [runs[1].clone(), runs[0].clone()];
    assert_eq!(ci_rollup(&reversed), Ci::Passing);
}

#[test]
fn a_run_of_another_app_does_not_hide_a_failure() {
    let runs = [
        run(1, 1, "test", "completed", Some("failure")),
        run(2, 2, "test", "completed", Some("success")),
    ];
    assert_eq!(ci_rollup(&runs), Ci::Failing);
}

#[test]
fn values_are_the_contract_words() {
    let words = [Ci::None, Ci::Pending, Ci::Failing, Ci::Passing].map(Ci::as_str);
    assert_eq!(words, ["none", "pending", "failing", "passing"]);
}
