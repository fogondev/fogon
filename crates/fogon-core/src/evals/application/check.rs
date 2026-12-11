//! `check_suite` and `grade_record`.

use std::collections::BTreeSet;

use super::{SuiteError, SuiteSource};
use crate::evals::domain::{
    Case, CaseGrade, EVAL_MAX_TIMEOUT_SECONDS, EVAL_TOKEN_CAP, GradeError, RunRecord, evaluate,
    grade, printable,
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
    /// One line per problem; empty when the suite is valid.
    pub problems: Vec<String>,
}

impl CheckReport {
    /// The summary line of a valid suite.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "evals: ok ({} cases, rubric v{}, {} records)",
            self.cases,
            self.rubric_version.unwrap_or_default(),
            self.records
        )
    }
}

/// Validates every case, the rubric, the files they refer to and the committed records.
///
/// # Errors
/// [`SuiteError`] when a directory of the suite cannot be read.
pub fn check_suite(source: &dyn SuiteSource) -> Result<CheckReport, SuiteError> {
    let mut problems = Vec::new();
    let files = source.cases()?;
    let mut ids = BTreeSet::new();
    for file in &files {
        match &file.case {
            Ok(case) => {
                ids.insert(case.id.clone());
                let at = |what: String| format!("cases/{}: {what}", file.name);
                problems.extend(case_problems(&file.name, case).into_iter().map(at));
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
    Ok(CheckReport {
        cases: files.len(),
        rubric_version,
        records: records.len(),
        problems,
    })
}

fn clean(text: &str) -> String {
    printable(text).chars().take(80).collect()
}

fn case_problems(name: &str, case: &Case) -> Vec<String> {
    let mut out = Vec::new();
    if case.version != 1 {
        out.push(format!("version {} is not supported (use 1)", case.version));
    }
    if case.id != name {
        out.push(format!("id {} differs from the file name", clean(&case.id)));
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
    seeded_problems(case, &mut out);
    out
}

/// What a case seeds besides the issue: its parent, pull requests and checks.
fn seeded_problems(case: &Case, out: &mut Vec<String>) {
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
    grade.rubric = evaluate(&rubric, &record.effects);
    grade.passed = grade.passed && grade.rubric.is_empty();
    Ok(grade)
}
