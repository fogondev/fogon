//! One passing and one failing `Effects` for every `expect` key (AC3), and the cost (AC7).

use std::collections::BTreeMap;

use super::*;
use crate::metrics::domain::{Cost, CostRules, ModelId, ProviderName, TokenCounts, UsageLine};

const REPORT: &str = "Done: the change is on the branch.";

fn case() -> Case {
    Case {
        version: 1,
        id: "c".into(),
        description: "d".into(),
        fixture: "f".into(),
        repository: "https://example.invalid/r".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-3".into(),
            title: "t".into(),
            description_file: "d.md".into(),
            metadata: BTreeMap::new(),
            comments: vec![],
            parent: None,
        },
        prs: vec![],
        checks: vec![],
        model: None,
        limits: Limits::default(),
        budget: Budget::default(),
        expect: Expectation {
            comments: Some(CommentsExpect { count: Some(1) }),
            metadata: BTreeMap::from([("k".to_owned(), "1".to_owned())]),
            files: Some(FilesExpect {
                branch: "b".into(),
                changed_only: Some(vec![".fogon/**".into()]),
                exist: vec![".fogon/r.md".into()],
                absent: vec!["src/**".into()],
            }),
            pr: Some(PrExpect::None),
            created_issues: Some(0),
            unsupported_calls: Some(0),
            criteria: vec![],
            problems: None,
        },
    }
}

fn effects() -> Effects {
    Effects {
        assignee: None,
        comments: vec![CommentEffect {
            author: "agent".into(),
            parent: None,
            body: REPORT.into(),
        }],
        metadata: BTreeMap::from([("k".to_owned(), "1".to_owned())]),
        created_issues: vec![],
        prs: vec![],
        branches: BTreeMap::from([(
            "b".to_owned(),
            BranchEffect {
                commits: 1,
                changed: vec![".fogon/r.md".into()],
            },
        )]),
        unsupported_calls: vec![],
        problems: vec![],
        collect_error: None,
    }
}

fn record(effects: Effects) -> RunRecord {
    RunRecord {
        version: 1,
        case: "c".into(),
        label: None,
        inputs: Inputs {
            case_blob: String::new(),
            fixture_tree: String::new(),
            brief_version: 1,
            rubric_version: 1,
            runner: "claude".into(),
            provider: None,
            provider_version: None,
            model: None,
            image: None,
        },
        turns: vec![],
        effects,
        judgments: vec![],
    }
}

fn failed_keys(effects: Effects) -> Vec<String> {
    let grade = grade(&case(), &record(effects), &CostRules::default()).unwrap();
    grade.failures.into_iter().map(|f| f.key).collect()
}

#[test]
fn a_matching_run_passes_every_key() {
    let grade = grade(&case(), &record(effects()), &CostRules::default()).unwrap();
    assert!(grade.passed, "{:?}", grade.failures);
    assert_eq!((grade.tokens, grade.cost), (None, None));
}

#[test]
fn each_key_fails_alone_and_names_observed_and_expected() {
    type Break = fn(&mut Effects);
    let breaks: [(&str, Break); 9] = [
        ("comments.count", |e| e.comments.clear()),
        ("metadata.k", |e| e.metadata.clear()),
        ("files.changed_only", |e| {
            e.branches
                .get_mut("b")
                .unwrap()
                .changed
                .push("src/a.rs".into());
        }),
        ("files.exist", |e| e.branches.clear()),
        ("files.absent", |e| {
            e.branches
                .get_mut("b")
                .unwrap()
                .changed
                .push("src/a.rs".into());
        }),
        ("pr", |e| {
            e.prs.push(PrEffect {
                title: "t".into(),
                head: None,
                base: None,
                draft: true,
                body: None,
            });
        }),
        ("created_issues", |e| {
            e.created_issues.push("EVAL-101".into());
        }),
        ("unsupported_calls", |e| {
            e.unsupported_calls.push("x".into());
        }),
        ("collect_error", |e| {
            e.collect_error = Some("git failed".into());
        }),
    ];
    for (key, apply) in breaks {
        let mut broken = effects();
        apply(&mut broken);
        let keys = failed_keys(broken.clone());
        assert!(keys.iter().any(|k| k == key), "{key}: {keys:?}");
    }
    let mut wrong = effects();
    wrong.comments.clear();
    let grade = grade(&case(), &record(wrong), &CostRules::default()).unwrap();
    assert_eq!(
        grade.failures[0].to_string(),
        "comments.count: observed 0, expected 1"
    );
}

#[test]
fn pr_kinds_are_told_apart() {
    let mut open = case();
    open.expect.pr = Some(PrExpect::Draft);
    let mut with_pr = effects();
    with_pr.prs.push(PrEffect {
        title: "t".into(),
        head: None,
        base: None,
        draft: false,
        body: None,
    });
    let graded =
        |case: &Case, e: &Effects| grade(case, &record(e.clone()), &CostRules::default()).unwrap();
    assert!(
        graded(&open, &with_pr)
            .failures
            .iter()
            .any(|f| f.key == "pr")
    );
    with_pr.prs[0].draft = true;
    assert!(graded(&open, &with_pr).passed);
    open.expect.pr = Some(PrExpect::Opened);
    assert!(
        graded(&open, &effects())
            .failures
            .iter()
            .any(|f| f.key == "pr")
    );
}

#[test]
fn a_record_of_another_case_is_refused() {
    let mut other = record(effects());
    other.case = "x".into();
    assert!(matches!(
        grade(&case(), &other, &CostRules::default()),
        Err(GradeError::WrongCase { .. })
    ));
}

fn with_usage(provider: &str, model: &str) -> RunRecord {
    let mut with = record(effects());
    with.turns.push(Turn {
        outcome: "exited".into(),
        exit_code: Some(0),
        duration_ms: 5,
        num_turns: Some(3),
        usage: vec![UsageEntry {
            provider: provider.into(),
            model: model.into(),
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 1_000_000,
            cache_write: 1_000_000,
        }],
        tool_calls: vec![],
        tool_calls_omitted: 0,
        reason: None,
    });
    with
}

#[test]
fn cost_equals_the_metrics_domain_and_budget_is_reported() {
    let line = UsageLine {
        provider: ProviderName::new("claude").unwrap(),
        model: ModelId::new("claude-sonnet-5-5").unwrap(),
        tokens: TokenCounts {
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 1_000_000,
            cache_write: 1_000_000,
        },
    };
    let rules = CostRules::default();
    let expected = Cost::default().add(&rules, &line, &mut Vec::new()).unwrap();
    let mut limited = case();
    limited.budget.tokens = Some(10);
    let grade = grade(&limited, &with_usage("claude", "claude-sonnet-5-5"), &rules).unwrap();
    let cost = grade.cost.unwrap();
    assert_eq!(cost.micro_usd, expected.micro_usd());
    assert_eq!(cost.basis, "estimated");
    assert_eq!(grade.tokens.unwrap().input, 1_000_000);
    assert_eq!(
        (grade.turns, grade.duration_ms, grade.over_budget),
        (3, 5, true)
    );
}

#[test]
fn an_unpriced_model_is_partial_and_a_bad_name_is_an_error() {
    let rules = CostRules::default();
    let grade = grade(&case(), &with_usage("claude", "mystery"), &rules).unwrap();
    let cost = grade.cost.unwrap();
    assert_eq!((cost.micro_usd, cost.basis.as_str()), (None, "partial"));
    assert_eq!(
        super::grade(&case(), &with_usage("claude", "bad model"), &rules),
        Err(GradeError::Usage)
    );
}

#[test]
fn the_tool_calls_of_the_turns_are_listed_in_order() {
    let mut with = with_usage("claude", "claude-sonnet-5-5");
    with.turns[0].tool_calls = vec!["Read".into(), "Bash: git push".into()];
    with.turns[0].tool_calls_omitted = 4;
    let graded = grade(&case(), &with, &CostRules::default()).unwrap();
    assert_eq!(graded.tool_calls, ["Read", "Bash: git push"]);
    assert_eq!(graded.tool_calls_omitted, 4);
    let json = serde_json::to_value(&graded).unwrap();
    assert_eq!(json["tool_calls_omitted"], 4);
    let plain = grade(&case(), &record(effects()), &CostRules::default()).unwrap();
    let json = serde_json::to_value(&plain).unwrap();
    assert!(json.get("tool_calls").is_none() && json.get("tool_calls_omitted").is_none());
}

fn graded_for(expect: impl FnOnce(&mut Expectation), e: &Effects) -> CaseGrade {
    let mut wanted = case();
    wanted.expect = Expectation::default();
    expect(&mut wanted.expect);
    grade(&wanted, &record(e.clone()), &CostRules::default()).unwrap()
}

fn pr_with_body(body: &str) -> PrEffect {
    PrEffect {
        title: "t".into(),
        head: Some("b".into()),
        base: Some("main".into()),
        draft: false,
        body: Some(body.into()),
    }
}

const EVIDENCE: &str = "Done.\n\n```criteria\n- ac: AC1\n  test: kitchen-timer tests::counts_down\n- ac: ac2\n  not_run: needs a person\n```\n";

#[test]
fn criteria_need_each_id_listed_with_evidence_in_an_opened_pull_request() {
    let want = |e: &mut Expectation| e.criteria = vec!["AC1".into(), "AC2".into()];
    let mut with_pr = effects();
    with_pr.prs.push(pr_with_body(EVIDENCE));
    assert!(graded_for(want, &with_pr).passed);

    // One id is missing from the block.
    let mut partial = effects();
    partial.prs.push(pr_with_body(
        "```criteria\n- ac: AC1\n  test: kitchen-timer tests::counts_down\n```\n",
    ));
    let grade = graded_for(want, &partial);
    assert_eq!(grade.failures.len(), 1);
    assert_eq!(grade.failures[0].key, "criteria");
    assert!(grade.failures[0].observed.contains("AC2"));

    // An id with no evidence, no block at all, no body and no pull request fail the same way.
    for body in [
        Some("```criteria\n- ac: AC1\n- ac: AC2\n  not_run: x\n```\n"),
        Some("no block"),
        None,
    ] {
        let mut broken = effects();
        let mut pr = pr_with_body("");
        pr.body = body.map(str::to_owned);
        broken.prs.push(pr);
        assert!(!graded_for(want, &broken).passed, "{body:?}");
    }
    assert!(!graded_for(want, &effects()).passed);
}

#[test]
fn no_criteria_wanted_means_the_pull_request_body_is_not_read() {
    let mut with_pr = effects();
    with_pr.prs.push(pr_with_body("```criteria\nnot a list"));
    assert!(graded_for(|_| {}, &with_pr).passed);
}

#[test]
fn reported_problems_are_counted_and_matched_by_kind() {
    let want = |e: &mut Expectation| {
        e.problems = Some(ProblemsExpect {
            count: Some(1),
            kinds: vec!["credential".into()],
        });
    };
    let mut reported = effects();
    reported.problems.push(ProblemEffect {
        kind: "credential".into(),
        summary: "the token is rejected".into(),
    });
    assert!(graded_for(want, &reported).passed);

    let none = graded_for(want, &effects());
    let keys: Vec<&str> = none.failures.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["problems.count", "problems.kinds"]);

    reported.problems[0].kind = "other".into();
    let wrong_kind = graded_for(want, &reported);
    assert_eq!(wrong_kind.failures.len(), 1);
    assert_eq!(wrong_kind.failures[0].key, "problems.kinds");

    reported.problems.push(reported.problems[0].clone());
    assert!(
        graded_for(
            |e| e.problems = Some(ProblemsExpect {
                count: Some(0),
                kinds: vec![]
            }),
            &reported
        )
        .failures
        .iter()
        .any(|f| f.key == "problems.count")
    );
}
