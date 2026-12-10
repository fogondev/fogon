//! `check_suite` and `grade_record`.

use std::collections::BTreeSet;

use super::{SuiteError, SuiteSource};
use crate::evals::domain::{
    BrigadeView, Case, CaseGrade, Comparison, EVAL_MAX_TIMEOUT_SECONDS, EVAL_TOKEN_CAP, GradeError,
    Graded, RunRecord, compare, evaluate, grade, printable,
};
use crate::metrics::domain::CostRules;

/// The outcome of checking a suite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// Cases read.
    pub cases: usize,
    /// Rubric version, when the rubric is valid.
    pub rubric_version: Option<u32>,
    /// Committed records read.
    pub records: usize,
    /// Scripted agents found.
    pub scripted: usize,
    /// One line per problem; empty when the suite is valid.
    pub problems: Vec<String>,
}

impl CheckReport {
    /// The summary line of a valid suite.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "evals: ok ({} cases, rubric v{}, {} records, {} scripted)",
            self.cases,
            self.rubric_version.unwrap_or_default(),
            self.records,
            self.scripted
        )
    }
}

/// Validates every case, the rubric, the files they refer to and the records against the role
/// pack and the workflow.
///
/// # Errors
/// [`SuiteError`] when a directory of the suite cannot be read.
pub fn check_suite(
    source: &dyn SuiteSource,
    brigade: &BrigadeView,
) -> Result<CheckReport, SuiteError> {
    let mut problems = Vec::new();
    let files = source.cases()?;
    let mut ids = BTreeSet::new();
    for file in &files {
        match &file.case {
            Ok(case) => {
                ids.insert(case.id.clone());
                let at = |what: String| format!("cases/{}: {what}", file.name);
                problems.extend(case_problems(&file.name, case, brigade).into_iter().map(at));
                problems.extend(
                    source
                        .file_problems(case)
                        .into_iter()
                        .map(|p| format!("cases/{}: {p}", file.name)),
                );
            }
            Err(reason) => problems.push(format!("cases/{}: {reason}", file.name)),
        }
    }
    let rubric_version = match source.rubric() {
        Ok(rubric) => Some(rubric.version),
        Err(reason) => {
            problems.push(format!("rubric.yaml: {reason}"));
            None
        }
    };
    let records = source.records()?;
    for file in &records {
        match &file.record {
            Ok(record) if !ids.contains(&record.case) => problems.push(format!(
                "records/{}: names the missing case {}",
                file.name,
                clean(&record.case)
            )),
            Ok(_) => {}
            Err(reason) => problems.push(format!("records/{}: {reason}", file.name)),
        }
    }
    let scripted = source.scripted()?;
    for id in &scripted {
        if !ids.contains(id) {
            problems.push(format!("scripted/{}: names a missing case", clean(id)));
        }
        match source.scripted_agent(id) {
            Ok(agent) => {
                if agent.case != *id {
                    problems.push(format!(
                        "scripted/{}: case {} differs from the file name",
                        clean(id),
                        clean(&agent.case)
                    ));
                }
                problems.extend(
                    agent
                        .problems()
                        .into_iter()
                        .map(|p| format!("scripted/{}: {p}", clean(id))),
                );
            }
            Err(reason) => problems.push(format!("scripted/{}: {reason}", clean(id))),
        }
    }
    Ok(CheckReport {
        cases: files.len(),
        rubric_version,
        records: records.len(),
        scripted: scripted.len(),
        problems,
    })
}

fn clean(text: &str) -> String {
    printable(text).chars().take(80).collect()
}

fn case_problems(name: &str, case: &Case, brigade: &BrigadeView) -> Vec<String> {
    let mut out = Vec::new();
    if case.version != 1 {
        out.push(format!("version {} is not supported (use 1)", case.version));
    }
    if case.id != name {
        out.push(format!("id {} differs from the file name", clean(&case.id)));
    }
    if !brigade.roles.contains(&case.role) {
        out.push(format!(
            "role {} is not in the role pack",
            clean(&case.role)
        ));
    } else if !brigade
        .handled
        .get(&case.role)
        .is_some_and(|handled| handled.contains(&case.issue.status))
    {
        out.push(format!(
            "role {} does not handle status {} in the workflow",
            case.role,
            clean(&case.issue.status)
        ));
    }
    if case
        .budget
        .tokens
        .is_some_and(|tokens| tokens > EVAL_TOKEN_CAP)
    {
        out.push(format!(
            "budget.tokens is above the {EVAL_TOKEN_CAP} cap of one invocation"
        ));
    }
    if case.limits.timeout_seconds > EVAL_MAX_TIMEOUT_SECONDS {
        out.push(format!(
            "limits.timeout_seconds is above {EVAL_MAX_TIMEOUT_SECONDS}"
        ));
    }
    for comment in &case.issue.comments {
        if comment.author != "human" && !brigade.roles.contains(&comment.author) {
            out.push(format!(
                "comment author {} is not a role",
                clean(&comment.author)
            ));
        }
    }
    seeded_problems(case, brigade, &mut out);
    let expected = case
        .expect
        .status
        .iter()
        .chain(case.expect.status_in.iter().flatten());
    for status in expected.chain(std::iter::once(&case.issue.status)) {
        if !brigade.statuses.contains(status) {
            out.push(format!("status {} is not in the workflow", clean(status)));
        }
    }
    out
}

/// What a case seeds besides the issue: its parent and creator, pull requests and checks.
fn seeded_problems(case: &Case, brigade: &BrigadeView, out: &mut Vec<String>) {
    if let Some(creator) = &case.issue.creator
        && creator != "human"
        && !brigade.roles.contains(creator)
    {
        out.push(format!(
            "issue creator {} is not a role or human",
            clean(creator)
        ));
    }
    if case
        .issue
        .parent
        .as_ref()
        .is_some_and(|parent| parent.key == case.issue.key)
    {
        out.push("issue parent is the issue itself".to_owned());
    }
    let branch = case.branch.as_ref().map(|b| b.name.as_str());
    let mut numbers = BTreeSet::new();
    for pr in &case.prs {
        if pr.number == 0 || !numbers.insert(pr.number) {
            out.push(format!("prs: number {} is zero or repeated", pr.number));
        }
        if Some(pr.head.as_str()) != branch {
            out.push(format!(
                "prs: #{} head {} is not the case's branch",
                pr.number,
                clean(&pr.head)
            ));
        }
    }
    for check in &case.checks {
        if check.branch.is_empty() || check.name.trim().is_empty() {
            out.push("checks: a check needs a branch and a name".to_owned());
        }
    }
}

/// Grades a record against its case, read from the suite.
///
/// # Errors
/// A one-line reason when the case is missing or invalid, or the record cannot be graded.
pub fn grade_record(
    source: &dyn SuiteSource,
    record: &RunRecord,
    rules: &CostRules,
) -> Result<CaseGrade, String> {
    let case = source.case(&record.case)?;
    let rubric = source.rubric()?;
    let mut grade = grade(&case, record, rules).map_err(|error: GradeError| error.to_string())?;
    grade.rubric = evaluate(&rubric, &case.issue.key, &record.effects);
    grade.passed = grade.passed && grade.rubric.is_empty();
    Ok(grade)
}

/// Grades two sets of records and compares them.
///
/// # Errors
/// A one-line reason when a record cannot be graded, the sides are not comparable, or the rubric
/// cannot be read.
pub fn compare_records(
    source: &dyn SuiteSource,
    baseline: Vec<RunRecord>,
    candidate: Vec<RunRecord>,
    rules: &CostRules,
) -> Result<Comparison, String> {
    let rubric = source.rubric()?;
    let grade_all = |records: Vec<RunRecord>| -> Result<Vec<Graded>, String> {
        records
            .into_iter()
            .map(|record| {
                grade_record(source, &record, rules).map(|grade| Graded { record, grade })
            })
            .collect()
    };
    compare(&grade_all(baseline)?, &grade_all(candidate)?, &rubric)
}
