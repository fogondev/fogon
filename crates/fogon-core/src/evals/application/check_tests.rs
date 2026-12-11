//! `check_suite` through a fake `SuiteSource`: one test per problem the check reports (AC2).

use std::collections::BTreeMap;

use super::*;
use crate::evals::domain::{
    BranchSpec, Budget, Case, CheckConclusion, CheckSpec, Expectation, IssueSpec, Limits,
    ParentSpec, PrSpec, Rubric, RunRecord,
};
use crate::metrics::domain::CostRules;

struct Fake {
    cases: Vec<CaseFile>,
    records: Vec<RecordFile>,
    rubric: Result<Rubric, String>,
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
        fixture: "f".into(),
        repository: "r".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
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
        expect: Expectation::default(),
    }
}

fn fake(cases: Vec<CaseFile>) -> Fake {
    Fake {
        cases,
        records: vec![],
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
    check_suite(source).unwrap().problems
}

#[test]
fn a_valid_suite_reports_its_counts() {
    let source = fake(vec![file("a", case("a"))]);
    let report = check_suite(&source).unwrap();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(
        report.summary(),
        "evals: ok (1 cases, rubric v1, 0 records)"
    );
}

#[test]
fn each_problem_is_reported_with_its_file() {
    let mut wrong_version = case("a");
    wrong_version.version = 2;
    let mut no_fixture = case("d");
    no_fixture.fixture = "missing".into();
    let source = fake(vec![
        file("renamed", case("a")),
        file("a", wrong_version),
        file("d", no_fixture),
        CaseFile {
            name: "e".into(),
            case: Err("unknown field `x`".into()),
        },
    ]);
    let found = problems(&source).join("\n");
    for needle in [
        "cases/renamed: id a differs from the file name",
        "cases/a: version 2 is not supported",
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
    let report = check_suite(&source).unwrap();
    assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
    assert!(report.problems[0].starts_with("cases/rich: budget.tokens"));
    assert!(report.problems[1].starts_with("cases/slow: limits.timeout_seconds"));
}

#[test]
fn what_a_case_seeds_is_checked_against_its_branch() {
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
    seeded.issue.parent = Some(ParentSpec {
        key: "EVAL-1".into(),
        title: "p".into(),
    });
    let found = problems(&fake(vec![file("a", seeded)]));
    for part in [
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
fn records_and_the_rubric_are_checked() {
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
    source.rubric = Err("missing".into());
    let found = problems(&source).join("\n");
    assert!(found.contains("records/r: names the missing case ghost"));
    assert!(found.contains("rubric.yaml: missing"));
    assert!(!found.contains("records/ok"));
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
            runner: "claude".into(),
            provider: None,
            provider_version: None,
            model: None,
            image: None,
        },
        turns: vec![],
        effects: Effects {
            assignee: None,
            comments: vec![],
            metadata: BTreeMap::new(),
            created_issues: vec![],
            prs: vec![],
            branches: BTreeMap::new(),
            unsupported_calls: vec![],
            problems: vec![],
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
