//! Comparison math and the refusal of incomparable sides, on fixed records.

use std::collections::BTreeMap;

use super::*;
use crate::evals::domain::{CostGrade, Effects, Inputs, Tokens, Turn};

fn record(case: &str) -> RunRecord {
    RunRecord {
        version: 1,
        case: case.into(),
        label: None,
        inputs: Inputs {
            case_blob: "c".into(),
            fixture_tree: "f".into(),
            brief_version: 1,
            rubric_version: 1,
            roles: BTreeMap::from([("ciso".to_owned(), "r1".to_owned())]),
            workflow: "w1".into(),
            runner: "scripted".into(),
            provider: None,
            provider_version: None,
            model: None,
            image: None,
        },
        turns: vec![Turn {
            role: "ciso".into(),
            outcome: "exited".into(),
            exit_code: Some(0),
            duration_ms: 0,
            num_turns: None,
            usage: vec![],
            reason: None,
        }],
        effects: Effects {
            status_changes: vec![],
            final_status: "x".into(),
            assignee: None,
            comments: vec![],
            metadata: BTreeMap::new(),
            created_issues: vec![],
            prs: vec![],
            branches: BTreeMap::new(),
            unsupported_calls: vec![],
            collect_error: None,
        },
        judgments: vec![],
    }
}

/// `usage` is `(tokens, micro-USD, milliseconds)`.
fn graded(case: &str, passed: bool, usage: (u64, u64, u64), failed: &[&str]) -> Graded {
    let (tokens, cost, ms) = usage;
    Graded {
        record: record(case),
        grade: CaseGrade {
            case: case.into(),
            label: None,
            passed,
            failures: vec![],
            tokens: Some(Tokens {
                input: tokens,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            }),
            cost: Some(CostGrade {
                micro_usd: Some(cost),
                basis: "estimated".into(),
            }),
            turns: 1,
            duration_ms: ms,
            over_budget: false,
            judgments: vec![],
            rubric: failed
                .iter()
                .map(|c| RubricFailure {
                    criterion: (*c).into(),
                    message: 0,
                    reason: "r".into(),
                })
                .collect(),
        },
    }
}

fn rubric() -> Rubric {
    let criterion = |id: &str| Criterion {
        id: id.into(),
        applies_to: AppliesTo::default(),
        kind: CriterionKind::Check(Check::NoLocalPaths),
    };
    Rubric {
        version: 1,
        changelog: vec![],
        grader: None,
        criteria: vec![criterion("header-valid"), criterion("max-words")],
    }
}

#[test]
fn percent_delta_rounds_toward_zero_and_skips_a_zero_base() {
    assert_eq!(percent_delta(100, 150), Some(50));
    assert_eq!(percent_delta(100, 50), Some(-50));
    assert_eq!(percent_delta(300, 400), Some(33));
    assert_eq!(percent_delta(0, 5), None);
    assert_eq!(percent_delta(u64::MAX, 0), Some(-100));
}

#[test]
fn medians_and_rates_use_fixed_records() {
    let base = [
        graded("a", true, (100, 10, 1000), &[]),
        graded("a", true, (300, 30, 3000), &[]),
        graded("a", false, (200, 20, 2000), &["header-valid"]),
        graded("a", true, (400, 41, 4000), &[]),
    ];
    let cand = [graded("a", true, (50, 5, 500), &[])];
    let result = compare(&base, &cand, &rubric()).unwrap();
    let case = &result.cases[0];
    assert_eq!(
        case.baseline,
        Side {
            passed: 3,
            total: 4,
            tokens: Some(250),
            cost: Some(25),
            duration_ms: 2500
        }
    );
    assert_eq!((case.candidate.passed, case.candidate.total), (1, 1));
    assert_eq!(
        case.rubric,
        [CriterionRate {
            criterion: "header-valid".into(),
            baseline: (3, 4),
            candidate: (1, 1)
        }]
    );
    assert_eq!((result.regressions, result.improvements), (0, 1));
    assert!(!result.single_sample);
}

#[test]
fn a_dropped_pass_rate_is_a_regression_and_one_record_each_is_a_single_sample() {
    let base = [
        graded("a", true, (1, 1, 1), &[]),
        graded("b", true, (1, 1, 1), &[]),
    ];
    let cand = [
        graded("a", false, (1, 1, 1), &[]),
        graded("b", true, (1, 1, 1), &[]),
    ];
    let result = compare(&base, &cand, &rubric()).unwrap();
    assert_eq!((result.regressions, result.improvements), (1, 0));
    assert!(result.single_sample);
    assert_eq!(result.cases[0].trend(), -1);
    assert_eq!(result.cases[1].trend(), 0);
}

#[test]
fn unequal_sample_sizes_compare_rates_not_counts() {
    let base = [
        graded("a", true, (1, 1, 1), &[]),
        graded("a", false, (1, 1, 1), &[]),
    ];
    let cand = [
        graded("a", true, (1, 1, 1), &[]),
        graded("a", true, (1, 1, 1), &[]),
        graded("a", false, (1, 1, 1), &[]),
        graded("a", false, (1, 1, 1), &[]),
    ];
    assert_eq!(compare(&base, &cand, &rubric()).unwrap().regressions, 0);
}

#[test]
fn each_suite_input_that_differs_is_refused_by_name() {
    type Edit = fn(&mut RunRecord);
    let edits: [(&str, Edit); 7] = [
        ("case_blob", |r| r.inputs.case_blob = "other".into()),
        ("fixture_tree", |r| r.inputs.fixture_tree = "other".into()),
        ("brief_version", |r| r.inputs.brief_version = 2),
        ("rubric_version", |r| r.inputs.rubric_version = 2),
        ("runner", |r| r.inputs.runner = "claude".into()),
        ("provider", |r| r.inputs.provider = Some("claude".into())),
        ("model", |r| r.inputs.model = Some("m".into())),
    ];
    for (field, edit) in edits {
        let base = [graded("a", true, (1, 1, 1), &[])];
        let mut other = graded("a", true, (1, 1, 1), &[]);
        edit(&mut other.record);
        let error = compare(&base, &[other], &rubric()).unwrap_err();
        assert!(error.contains(&format!("differ in {field} ")), "{error}");
    }
}

#[test]
fn differing_roles_and_workflow_are_listed_as_under_test() {
    let base = [graded("a", true, (1, 1, 1), &[])];
    let mut other = graded("a", true, (1, 1, 1), &[]);
    other.record.inputs.roles.insert("ciso".into(), "r2".into());
    other
        .record
        .inputs
        .roles
        .insert("devops".into(), "d1".into());
    other.record.inputs.workflow = "w2".into();
    let result = compare(&base, &[other], &rubric()).unwrap();
    assert_eq!(
        result.under_test,
        ["roles/ciso", "roles/devops", "workflow"]
    );
}

#[test]
fn cases_on_one_side_only_are_listed_and_no_common_case_is_refused() {
    let base = [
        graded("a", true, (1, 1, 1), &[]),
        graded("only-base", true, (1, 1, 1), &[]),
    ];
    let cand = [graded("a", true, (1, 1, 1), &[])];
    assert_eq!(
        compare(&base, &cand, &rubric()).unwrap().unpaired,
        ["only-base"]
    );
    assert!(compare(&base[1..], &cand, &rubric()).is_err());
}

fn judged(case: &str, verdict: Verdict, model: &str, prompt: u32) -> Graded {
    let mut g = graded(case, true, (1, 1, 1), &[]);
    g.record.judgments.push(Judgment {
        message: 0,
        criterion: "clear".into(),
        verdict,
        reason: String::new(),
        grader: JudgmentGrader {
            provider: "claude-code".into(),
            model: model.into(),
            cli_version: "2.1.332".into(),
            image: "sha256:x".into(),
        },
        rubric_version: 2,
        grader_prompt_version: prompt,
        call: 1,
        usage: vec![],
    });
    g
}

#[test]
fn judgments_with_a_different_grader_model_or_prompt_version_are_refused() {
    let base = [judged("a", Verdict::Pass, "m1", 1)];
    for (cand, field) in [
        (judged("a", Verdict::Pass, "m2", 1), "grader.model"),
        (judged("a", Verdict::Pass, "m1", 2), "grader_prompt_version"),
    ] {
        let error = compare(&base, &[cand], &rubric()).unwrap_err();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn judge_rates_count_ungraded_apart_and_never_touch_regressions() {
    let base = [
        judged("a", Verdict::Pass, "m1", 1),
        judged("a", Verdict::Ungraded, "m1", 1),
    ];
    let cand = [judged("a", Verdict::Fail, "m1", 1)];
    let result = compare(&base, &cand, &rubric()).unwrap();
    assert_eq!(result.regressions, 0);
    assert_eq!(
        result.judged,
        [JudgeRate {
            criterion: "clear".into(),
            baseline: Some((1, 0, 1)),
            candidate: Some((0, 1, 0)),
        }]
    );
}

#[test]
fn one_unjudged_side_is_not_refused_and_has_no_rate() {
    let base = [judged("a", Verdict::Pass, "m1", 1)];
    let cand = [graded("a", true, (1, 1, 1), &[])];
    let result = compare(&base, &cand, &rubric()).unwrap();
    assert_eq!(result.judged[0].candidate, None);
    assert_eq!(result.judged[0].baseline, Some((1, 0, 0)));
}
