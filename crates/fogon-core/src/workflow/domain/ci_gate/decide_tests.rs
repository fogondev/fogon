use std::time::Duration;

use super::*;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn case() -> Case<'static> {
    Case {
        key: "FOGO-1",
        repo: "o/r",
        base: "develop",
        pr: 7,
        head: HEAD,
    }
}

fn pull() -> Pull {
    Pull {
        state: "open".into(),
        merged: false,
        head_ref: "fogon/FOGO-1".into(),
        head_sha: HEAD.into(),
        head_repo: Some("o/r".into()),
        base_ref: "develop".into(),
        base_repo: Some("o/r".into()),
        mergeable: Some(true),
        mergeable_state: Some("clean".into()),
        title: None,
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
        app_slug: Some("github-actions".into()),
    }
}

fn green() -> Vec<CheckRun> {
    vec![
        run(1, "test", "completed", Some("success")),
        run(2, "lint", "completed", Some("success")),
    ]
}

fn at(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

fn go(pull: &Pull, runs: &[CheckRun], secs: u64) -> Decision {
    judge(pull, &required(), runs, secs)
}

fn judge(pull: &Pull, required: &[RequiredCheck], runs: &[CheckRun], secs: u64) -> Decision {
    let case = case();
    let seen = Observation {
        case: &case,
        pull,
        required,
        runs,
        children: &[],
    };
    decide(&seen, at(secs), &Limits::default())
}

fn child(key: &str, status: &str, kind: Option<&str>) -> Child {
    Child {
        key: key.to_owned(),
        status: status.to_owned(),
        kind: kind.map(str::to_owned),
    }
}

fn with_children(children: &[Child]) -> Decision {
    let case = case();
    let pull = pull();
    let required = required();
    let runs = green();
    let seen = Observation {
        case: &case,
        pull: &pull,
        required: &required,
        runs: &runs,
        children,
    };
    decide(&seen, at(0), &Limits::default())
}

#[test]
fn an_open_infrastructure_child_is_a_finding_that_names_it() {
    let found = rejected(with_children(&[child(
        "FOGO-9",
        "in_dev",
        Some("infrastructure"),
    )]));
    assert_eq!(
        issues(&found),
        ["infrastructure sub-issue FOGO-9 is not merged yet"]
    );
    assert!(
        found.findings[0]
            .fix
            .contains("wait for FOGO-9 to be merged")
    );
}

#[test]
fn done_cancelled_and_other_kind_children_do_not_block() {
    let children = [
        child("FOGO-1", "done", Some("infrastructure")),
        child("FOGO-2", "cancelled", Some("infrastructure")),
        child("FOGO-3", "in_dev", None),
        child("FOGO-4", "in_dev", Some("test_suite")),
    ];
    assert_eq!(
        with_children(&children),
        Decision::Approved {
            ignored: vec![],
            jobs: vec![Some(1), Some(2)]
        }
    );
}

#[test]
fn every_open_infrastructure_child_gets_its_own_finding() {
    let children = [
        child("FOGO-5", "infra", Some("infrastructure")),
        child("FOGO-6", "security_review", Some("infrastructure")),
    ];
    assert_eq!(issues(&rejected(with_children(&children))).len(), 2);
}

fn rejected(decision: Decision) -> Rejection {
    match decision {
        Decision::Rejected(r) => r,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

fn issues(r: &Rejection) -> Vec<&str> {
    r.findings.iter().map(|f| f.issue.as_str()).collect()
}

#[test]
fn approves_when_every_required_check_passes_on_the_matching_head() {
    // The approval names the Actions job of each required check, for the criteria mapping.
    assert_eq!(
        go(&pull(), &green(), 0),
        Decision::Approved {
            ignored: vec![],
            jobs: vec![Some(1), Some(2)]
        }
    );
}

#[test]
fn a_failing_check_rejects_at_once_naming_the_check_and_its_run() {
    for conclusion in [
        "failure",
        "cancelled",
        "timed_out",
        "action_required",
        "stale",
        "startup_failure",
        "something_new",
    ] {
        let runs = vec![
            run(1, "test", "completed", Some(conclusion)),
            run(2, "lint", "in_progress", None),
        ];
        let rejection = rejected(go(&pull(), &runs, 5));
        assert_eq!(rejection.findings.len(), 1, "{conclusion}");
        assert_eq!(
            rejection.findings[0].location.as_deref(),
            Some("check test (run 10, job 1)")
        );
        assert_eq!(rejection.pending, ["lint"]);
    }
}

#[test]
fn neutral_and_skipped_pass_and_a_rerun_replaces_the_earlier_result() {
    let runs = vec![
        run(1, "test", "completed", Some("neutral")),
        run(2, "lint", "completed", Some("skipped")),
    ];
    assert!(matches!(go(&pull(), &runs, 0), Decision::Approved { .. }));
    let mut rerun = green();
    rerun.push(run(9, "test", "completed", Some("failure")));
    assert!(matches!(go(&pull(), &rerun, 0), Decision::Rejected(_)));
    let mut healed = vec![run(1, "test", "completed", Some("failure"))];
    healed.extend([
        run(5, "test", "completed", Some("success")),
        run(2, "lint", "completed", Some("success")),
    ]);
    assert!(matches!(go(&pull(), &healed, 0), Decision::Approved { .. }));
}

#[test]
fn a_check_from_another_source_never_counts() {
    // A forged check run with the right name from another app, and nothing from Actions.
    let mut forged = green();
    for r in &mut forged {
        r.app_id = Some(99);
        r.app_slug = Some("evil-app".into());
    }
    assert_eq!(go(&pull(), &forged, 60), Decision::Wait);
    let rejection = rejected(go(&pull(), &forged, 600));
    assert_eq!(
        issues(&rejection)[0],
        format!("no CI run for {HEAD} after 10 minutes")
    );
    assert!(rejection.ignored[0].contains("was ignored: not the required source"));
    // It does not replace the real result either.
    let mut mixed = vec![run(1, "test", "completed", Some("failure"))];
    mixed.push(CheckRun {
        app_slug: Some("evil-app".into()),
        app_id: Some(99),
        ..run(50, "test", "completed", Some("success"))
    });
    mixed.push(run(2, "lint", "completed", Some("success")));
    assert!(matches!(go(&pull(), &mixed, 0), Decision::Rejected(_)));
}

#[test]
fn a_rule_with_an_integration_id_accepts_only_that_app() {
    let pinned = vec![RequiredCheck {
        context: "scan".into(),
        integration_id: Some(42),
    }];
    let from = |app_id, slug: &str| CheckRun {
        app_id: Some(app_id),
        app_slug: Some(slug.into()),
        ..run(1, "scan", "completed", Some("success"))
    };
    let decide_with = |runs: &[CheckRun]| judge(&pull(), &pinned, runs, 0);
    assert!(matches!(
        decide_with(&[from(42, "scanner")]),
        Decision::Approved { .. }
    ));
    assert_eq!(
        decide_with(&[from(15368, "github-actions")]),
        Decision::Wait
    );
}

#[test]
fn a_conflict_rejects_and_unknown_mergeability_waits_then_rejects() {
    let mut conflicting = pull();
    conflicting.mergeable = Some(false);
    assert_eq!(
        issues(&rejected(go(&conflicting, &green(), 0))),
        ["conflict with develop"]
    );
    let mut dirty = pull();
    dirty.mergeable_state = Some("dirty".into());
    assert_eq!(
        issues(&rejected(go(&dirty, &green(), 0))),
        ["conflict with develop"]
    );
    let mut unknown = pull();
    unknown.mergeable = None;
    unknown.mergeable_state = Some("unknown".into());
    assert_eq!(go(&unknown, &green(), 10), Decision::Wait);
    assert_eq!(
        issues(&rejected(go(&unknown, &green(), 1800))),
        ["GitHub did not compute mergeability within the wait"]
    );
}

#[test]
fn a_head_mismatch_names_both_commits() {
    let mut moved = pull();
    moved.head_sha = "f".repeat(40);
    let rejection = rejected(go(&moved, &green(), 0));
    assert_eq!(
        issues(&rejection),
        [format!(
            "head mismatch: handed off {HEAD}, pull request head is {f}, and {f} changes files outside .fogon/reviews/ or is not a later commit of {HEAD}",
            f = "f".repeat(40)
        )]
    );
}

#[test]
fn a_closed_pull_request_a_wrong_branch_a_fork_or_a_wrong_base_each_give_a_finding() {
    let mut closed = pull();
    closed.state = "closed".into();
    closed.merged = true;
    assert_eq!(
        issues(&rejected(go(&closed, &green(), 0))),
        ["pull request #7 is not open"]
    );
    let mut branch = pull();
    branch.head_ref = "feature".into();
    assert_eq!(
        issues(&rejected(go(&branch, &green(), 0))),
        ["pull request #7 is not the branch fogon/FOGO-1 of o/r"]
    );
    let mut fork = pull();
    fork.head_repo = Some("someone/r".into());
    assert!(issues(&rejected(go(&fork, &green(), 0)))[0].contains("is not the branch"));
    let mut deleted = pull();
    deleted.head_repo = None;
    assert!(issues(&rejected(go(&deleted, &green(), 0)))[0].contains("is not the branch"));
    let mut base = pull();
    base.base_ref = "main".into();
    let rejection = rejected(go(&base, &green(), 0));
    assert_eq!(
        issues(&rejection),
        ["pull request #7 targets main, not develop"]
    );
    assert_eq!(
        rejection.findings[0].fix,
        "retarget the pull request to develop"
    );
}

#[test]
fn missing_checks_wait_until_no_run_and_pending_ones_until_the_timeout() {
    assert_eq!(go(&pull(), &[], 599), Decision::Wait);
    assert_eq!(
        issues(&rejected(go(&pull(), &[], 600))),
        [format!("no CI run for {HEAD} after 10 minutes")]
    );
    let partial = vec![run(1, "test", "completed", Some("success"))];
    assert_eq!(go(&pull(), &partial, 700), Decision::Wait);
    assert_eq!(
        issues(&rejected(go(&pull(), &partial, 1800))),
        ["check lint never reported"]
    );
    let pending = vec![
        run(1, "test", "completed", Some("success")),
        run(2, "lint", "queued", None),
    ];
    assert_eq!(go(&pull(), &pending, 1799), Decision::Wait);
    assert_eq!(
        issues(&rejected(go(&pull(), &pending, 1800))),
        ["check lint did not finish within 30 minutes"]
    );
}

#[test]
fn it_never_approves_without_every_required_check_passing() {
    let mut runs = green();
    runs.pop();
    for secs in [0, 600, 1800, 100_000] {
        assert!(!matches!(
            go(&pull(), &runs, secs),
            Decision::Approved { .. }
        ));
    }
}

#[test]
fn check_names_are_cleaned_before_they_reach_a_comment() {
    assert_eq!(clean_name("a`b\u{1b}c"), "abc");
    assert_eq!(
        clean_name("x MENTION://agent/1 y"),
        "x [mention link removed]agent/1 y"
    );
    assert_eq!(clean_name(&"n".repeat(150)).len(), 100);
}
