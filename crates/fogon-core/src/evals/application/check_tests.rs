//! `check_suite` through a fake `SuiteSource`: one test per problem the check reports (AC2).

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::evals::domain::{
    BranchSpec, BrigadeView, Budget, Case, CheckConclusion, CheckSpec, Expectation, IssueSpec,
    Limits, ParentSpec, PrSpec, Rubric, RunRecord, ScriptStep, ScriptedAgent,
};
use crate::metrics::domain::CostRules;

struct Fake {
    cases: Vec<CaseFile>,
    records: Vec<RecordFile>,
    scripted: Vec<String>,
    agents: BTreeMap<String, Result<ScriptedAgent, String>>,
    rubric: Result<Rubric, String>,
}

fn agent(case: &str, steps: Vec<ScriptStep>) -> ScriptedAgent {
    ScriptedAgent {
        version: 1,
        case: case.into(),
        steps,
    }
}

impl SuiteSource for Fake {
    fn cases(&self) -> Result<Vec<CaseFile>, SuiteError> {
        Ok(self.cases.clone())
    }
    fn case(&self, id: &str) -> Result<Case, String> {
        self.cases
            .iter()
            .find_map(|f| f.case.clone().ok().filter(|c| c.id == id))
            .ok_or_else(|| "no such case".to_owned())
    }
    fn rubric(&self) -> Result<Rubric, String> {
        self.rubric.clone()
    }
    fn records(&self) -> Result<Vec<RecordFile>, SuiteError> {
        Ok(self.records.clone())
    }
    fn scripted(&self) -> Result<Vec<String>, SuiteError> {
        Ok(self.scripted.clone())
    }
    fn scripted_agent(&self, id: &str) -> Result<ScriptedAgent, String> {
        self.agents
            .get(id)
            .cloned()
            .unwrap_or_else(|| Ok(agent(id, vec![])))
    }
    fn file_problems(&self, case: &Case) -> Vec<String> {
        if case.fixture == "missing" {
            vec!["fixture missing: not found".into()]
        } else {
            vec![]
        }
    }
}

fn case(id: &str) -> Case {
    Case {
        version: 1,
        id: id.into(),
        description: "d".into(),
        role: "ciso".into(),
        fixture: "f".into(),
        repository: "r".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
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
        expect: Expectation::default(),
    }
}

fn brigade() -> BrigadeView {
    let set = |items: &[&str]| {
        items
            .iter()
            .map(|s| (*s).to_owned())
            .collect::<BTreeSet<_>>()
    };
    BrigadeView {
        roles: set(&["ciso", "architect"]),
        statuses: set(&["design_review", "spec_ready"]),
        handled: BTreeMap::from([("ciso".to_owned(), set(&["design_review"]))]),
    }
}

fn fake(cases: Vec<CaseFile>) -> Fake {
    Fake {
        cases,
        records: vec![],
        scripted: vec![],
        agents: BTreeMap::new(),
        rubric: Ok(Rubric {
            version: 1,
            changelog: vec![],
            grader: None,
            criteria: vec![],
        }),
    }
}

fn file(name: &str, case: Case) -> CaseFile {
    CaseFile {
        name: name.into(),
        case: Ok(case),
    }
}

fn problems(source: &Fake) -> Vec<String> {
    check_suite(source, &brigade()).unwrap().problems
}

#[test]
fn a_valid_suite_reports_its_counts() {
    let mut source = fake(vec![file("a", case("a"))]);
    source.scripted = vec!["a".into()];
    let report = check_suite(&source, &brigade()).unwrap();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(
        report.summary(),
        "evals: ok (1 cases, rubric v1, 0 records, 1 scripted)"
    );
}

#[test]
fn each_problem_is_reported_with_its_file() {
    let mut wrong_role = case("a");
    wrong_role.role = "cook".into();
    let mut wrong_status = case("b");
    wrong_status.issue.status = "spec_ready".into();
    let mut bad_expect = case("c");
    bad_expect.expect.status = Some("nowhere".into());
    let mut no_fixture = case("d");
    no_fixture.fixture = "missing".into();
    let source = fake(vec![
        file("renamed", case("a")),
        file("a", wrong_role),
        file("b", wrong_status),
        file("c", bad_expect),
        file("d", no_fixture),
        CaseFile {
            name: "e".into(),
            case: Err("unknown field `x`".into()),
        },
    ]);
    let found = problems(&source).join("\n");
    for needle in [
        "cases/renamed: id a differs from the file name",
        "cases/a: role cook is not in the role pack",
        "cases/b: role ciso does not handle status spec_ready",
        "cases/c: status nowhere is not in the workflow",
        "cases/d: fixture missing: not found",
        "cases/e: unknown field `x`",
    ] {
        assert!(found.contains(needle), "{needle} in\n{found}");
    }
}

#[test]
fn a_budget_over_the_cap_and_a_timeout_over_the_ceiling_are_refused_by_case_and_field() {
    // AC 72 (S3, S5)
    let mut rich = case("rich");
    rich.budget.tokens = Some(u64::MAX);
    let mut slow = case("slow");
    slow.limits.timeout_seconds = 3_601;
    let mut edge = case("edge");
    edge.budget.tokens = Some(5_000_000);
    edge.limits.timeout_seconds = 3_600;
    let source = fake(vec![
        file("rich", rich),
        file("slow", slow),
        file("edge", edge),
    ]);
    let report = check_suite(&source, &brigade()).unwrap();
    assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
    assert!(report.problems[0].starts_with("cases/rich: budget.tokens"));
    assert!(report.problems[1].starts_with("cases/slow: limits.timeout_seconds"));
}

#[test]
fn what_a_case_seeds_is_checked_against_its_branch_and_the_role_pack() {
    let mut seeded = case("a");
    seeded.branch = Some(BranchSpec {
        name: "fogon/EVAL-1".into(),
        overlay: None,
    });
    let pr = |number: u32, head: &str| PrSpec {
        number,
        title: "t".into(),
        head: head.into(),
        base: "main".into(),
        draft: false,
    };
    seeded.prs = vec![pr(1, "fogon/EVAL-1")];
    seeded.checks = vec![CheckSpec {
        branch: "fogon/EVAL-1".into(),
        name: "ci".into(),
        conclusion: CheckConclusion::Success,
    }];
    seeded.issue.creator = Some("architect".into());
    seeded.issue.parent = Some(ParentSpec {
        key: "EVAL-2".into(),
        title: "p".into(),
    });
    assert_eq!(problems(&fake(vec![file("a", seeded.clone())])).len(), 0);

    seeded.prs = vec![
        pr(1, "elsewhere"),
        pr(1, "fogon/EVAL-1"),
        pr(0, "fogon/EVAL-1"),
    ];
    seeded.checks[0].name = " ".into();
    seeded.issue.creator = Some("nobody".into());
    seeded.issue.parent = Some(ParentSpec {
        key: "EVAL-1".into(),
        title: "p".into(),
    });
    let found = problems(&fake(vec![file("a", seeded)]));
    for part in [
        "issue creator nobody is not a role or human",
        "issue parent is the issue itself",
        "prs: #1 head elsewhere is not the case's branch",
        "prs: number 1 is zero or repeated",
        "prs: number 0 is zero or repeated",
        "checks: a check needs a branch and a name",
    ] {
        assert!(found.iter().any(|p| p.contains(part)), "{part}: {found:?}");
    }
}

#[test]
fn records_scripted_agents_and_the_rubric_are_checked() {
    let mut source = fake(vec![file("a", case("a"))]);
    let mut record = grade_record_fixture("ghost");
    source.records = vec![RecordFile {
        name: "r".into(),
        record: Ok(record.clone()),
    }];
    record.case = "a".into();
    source.records.push(RecordFile {
        name: "ok".into(),
        record: Ok(record),
    });
    source.scripted = vec!["ghost".into()];
    source.rubric = Err("missing".into());
    let found = problems(&source).join("\n");
    assert!(found.contains("records/r: names the missing case ghost"));
    assert!(found.contains("scripted/ghost: names a missing case"));
    assert!(found.contains("rubric.yaml: missing"));
    assert!(!found.contains("records/ok"));
}

#[test]
fn scripted_agents_are_validated() {
    let mut source = fake(vec![file("a", case("a")), file("b", case("b"))]);
    source.scripted = vec!["a".into(), "b".into()];
    let bad_run = ScriptStep {
        run: Some(vec!["sh".into()]),
        ..ScriptStep::default()
    };
    source
        .agents
        .insert("a".into(), Ok(agent("a", vec![bad_run])));
    source.agents.insert(
        "b".into(),
        Err("invalid scripted agent: unknown field".into()),
    );
    let found = problems(&source).join("\n");
    assert!(found.contains("scripted/a: step 1: run: sh is not multica, gh or git"));
    assert!(found.contains("scripted/b: invalid scripted agent"));
    source.agents.insert("b".into(), Ok(agent("other", vec![])));
    let found = problems(&source).join("\n");
    assert!(found.contains("scripted/b: case other differs from the file name"));
}

fn grade_record_fixture(case_id: &str) -> RunRecord {
    use crate::evals::domain::{Effects, Inputs};
    RunRecord {
        version: 1,
        case: case_id.into(),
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
        effects: Effects {
            status_changes: vec![],
            final_status: "design_review".into(),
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

#[test]
fn grade_record_loads_the_case_from_the_suite() {
    let source = fake(vec![file("a", case("a"))]);
    let graded = grade_record(&source, &grade_record_fixture("a"), &CostRules::default()).unwrap();
    assert!(graded.passed);
    let error = grade_record(&source, &grade_record_fixture("zzz"), &CostRules::default());
    assert_eq!(error, Err("no such case".to_owned()));
}
