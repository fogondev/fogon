//! One passing and one failing `Effects` for every `expect` key (AC3), and the cost (AC7).

use std::collections::BTreeMap;

use super::*;
use crate::metrics::domain::{Cost, CostRules, ModelId, ProviderName, TokenCounts, UsageLine};

const VERDICT: &str = "```yaml\nfogon: verdict\nfrom: Ana (ciso)\nto: [architect]\ntask: EVAL-3\nresult: rejected\n```\nNo auth.";

fn case() -> Case {
    Case {
        version: 1,
        id: "c".into(),
        description: "d".into(),
        role: "ciso".into(),
        fixture: "f".into(),
        repository: "https://example.invalid/r".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-3".into(),
            title: "t".into(),
            description_file: "d.md".into(),
            status: "design_review".into(),
            metadata: BTreeMap::new(),
            comments: vec![],
            parent: None,
            creator: None,
        },
        prs: vec![],
        checks: vec![],
        model: None,
        limits: Limits::default(),
        budget: Budget::default(),
        expect: Expectation {
            status: Some("spec_ready".into()),
            status_in: Some(vec!["spec_ready".into(), "blocked".into()]),
            comments: Some(CommentsExpect {
                count: Some(1),
                kinds: Some(vec!["verdict".into()]),
                to: Some(vec!["architect".into()]),
                verdict: Some("rejected".into()),
            }),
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
        },
    }
}

fn effects() -> Effects {
    Effects {
        status_changes: vec![],
        final_status: "spec_ready".into(),
        assignee: None,
        comments: vec![CommentEffect {
            author: "ciso".into(),
            parent: None,
            body: VERDICT.into(),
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
            roles: BTreeMap::new(),
            workflow: String::new(),
            runner: "scripted".into(),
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
    let breaks: [(&str, Break); 14] = [
        ("status", |e| e.final_status = "in_dev".into()),
        ("status_in", |e| e.final_status = "done".into()),
        ("comments.count", |e| e.comments.clear()),
        ("comments.kinds", |e| e.comments[0].body = "plain".into()),
        ("comments.to", |e| {
            e.comments[0].body = VERDICT.replace("[architect]", "[human]");
        }),
        ("comments.verdict", |e| {
            e.comments[0].body = VERDICT.replace("rejected", "approved");
        }),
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
    wrong.final_status = "in_dev".into();
    let grade = grade(&case(), &record(wrong), &CostRules::default()).unwrap();
    assert_eq!(
        grade.failures[0].to_string(),
        "status: observed \"in_dev\", expected \"spec_ready\""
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
        role: "ciso".into(),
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
    with.turns[0].tool_calls = vec!["Read".into(), "Bash: fogon handoff".into()];
    with.turns[0].tool_calls_omitted = 4;
    let graded = grade(&case(), &with, &CostRules::default()).unwrap();
    assert_eq!(graded.tool_calls, ["Read", "Bash: fogon handoff"]);
    assert_eq!(graded.tool_calls_omitted, 4);
    let json = serde_json::to_value(&graded).unwrap();
    assert_eq!(json["tool_calls_omitted"], 4);
    let plain = grade(&case(), &record(effects()), &CostRules::default()).unwrap();
    let json = serde_json::to_value(&plain).unwrap();
    assert!(json.get("tool_calls").is_none() && json.get("tool_calls_omitted").is_none());
}
