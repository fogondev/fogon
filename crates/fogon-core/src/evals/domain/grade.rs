//! Grading: a run record against the expectations of its case.

use std::fmt;

use serde::Serialize;

use super::{
    Case, CommentsExpect, Effects, FilesExpect, Glob, PrExpect, ProblemsExpect, RubricFailure,
    RunRecord,
};
use crate::check::domain::criteria_block;
use crate::metrics::domain::{Cost, CostRules, ModelId, ProviderName, TokenCounts, UsageLine};

/// An expectation that did not hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// The `expect` key, such as `comments.count` or `metadata.reviewed`.
    pub key: String,
    /// What the run did.
    pub observed: String,
    /// What the case wanted.
    pub expected: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: observed {}, expected {}",
            self.key, self.observed, self.expected
        )
    }
}

/// Why a record cannot be graded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GradeError {
    /// The record is for another case.
    #[error("record is for case {record}, not {case}")]
    WrongCase {
        /// The case given.
        case: String,
        /// The case the record names.
        record: String,
    },
    /// A provider or model name in the usage is not valid.
    #[error("invalid provider or model name in the usage of the record")]
    Usage,
    /// The token or cost sums do not fit in 64 bits.
    #[error("the usage of the record is too large to total")]
    Overflow,
}

/// Tokens of a run, summed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Tokens {
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
}

/// The estimated cost of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CostGrade {
    /// Micro-USD, when at least one row has a price.
    pub micro_usd: Option<u64>,
    /// `estimated`, `partial` (some rows unpriced or subscription) or `tokens only`.
    pub basis: String,
}

/// The grade of one record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseGrade {
    /// The case id.
    pub case: String,
    /// The label of the record.
    pub label: Option<String>,
    /// Whether every expectation held.
    pub passed: bool,
    /// The expectations that did not.
    pub failures: Vec<Failure>,
    /// Tokens, when the record has usage.
    pub tokens: Option<Tokens>,
    /// Cost, when the record has usage.
    pub cost: Option<CostGrade>,
    /// Agent turns reported by the provider.
    pub turns: u32,
    /// What the agent did, in order (`Read`, `Bash: git push`); empty in older records.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<String>,
    /// The calls after the ones listed in `tool_calls`.
    #[serde(skip_serializing_if = "super::record::is_zero")]
    pub tool_calls_omitted: u32,
    /// Wall time of the run.
    pub duration_ms: u64,
    /// Whether the tokens exceed the case's budget.
    pub over_budget: bool,
    /// Rubric criteria the comments did not meet; they fail the grade too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rubric: Vec<RubricFailure>,
    /// The record's stored model judgments. They never change `passed` (F7).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub judgments: Vec<super::Judgment>,
}

/// Grades `record` against `case`; cost uses `rules`.
///
/// # Errors
/// [`GradeError`] when the record is for another case or its usage is invalid or too large.
pub fn grade(case: &Case, record: &RunRecord, rules: &CostRules) -> Result<CaseGrade, GradeError> {
    if record.case != case.id {
        return Err(GradeError::WrongCase {
            case: case.id.clone(),
            record: record.case.clone(),
        });
    }
    let mut failures = check(case, &record.effects);
    if let Some(error) = &record.effects.collect_error {
        failures.push(failure("collect_error", error, "none"));
    }
    let mut cost = Cost::default();
    let mut unpriced = Vec::new();
    let mut sums = None::<Tokens>;
    for entry in record.turns.iter().flat_map(|turn| &turn.usage) {
        let tokens = TokenCounts {
            input: entry.input,
            output: entry.output,
            cache_read: entry.cache_read,
            cache_write: entry.cache_write,
        };
        let line = UsageLine {
            provider: ProviderName::new(&entry.provider).map_err(|_| GradeError::Usage)?,
            model: ModelId::new(&entry.model).map_err(|_| GradeError::Usage)?,
            tokens,
        };
        cost = cost
            .add(rules, &line, &mut unpriced)
            .ok_or(GradeError::Overflow)?;
        let total = sums.get_or_insert(Tokens {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        });
        for (sum, add) in [
            (&mut total.input, tokens.input),
            (&mut total.output, tokens.output),
            (&mut total.cache_read, tokens.cache_read),
            (&mut total.cache_write, tokens.cache_write),
        ] {
            *sum = sum.checked_add(add).ok_or(GradeError::Overflow)?;
        }
    }
    let basis = if cost.only_subscription() {
        "tokens only"
    } else if cost.complete() {
        "estimated"
    } else {
        "partial"
    };
    let all_tokens = sums.map(|t| [t.input, t.output, t.cache_read, t.cache_write]);
    let over_budget = case.budget.tokens.is_some_and(|limit| {
        all_tokens.is_some_and(|t| t.iter().fold(0u64, |a, b| a.saturating_add(*b)) > limit)
    });
    Ok(CaseGrade {
        case: case.id.clone(),
        label: record.label.clone(),
        passed: failures.is_empty(),
        failures,
        tokens: sums,
        cost: sums.map(|_| CostGrade {
            micro_usd: cost.micro_usd(),
            basis: basis.to_owned(),
        }),
        turns: record.turns.iter().filter_map(|t| t.num_turns).sum(),
        tool_calls: record
            .turns
            .iter()
            .flat_map(|t| t.tool_calls.iter().cloned())
            .collect(),
        tool_calls_omitted: record.turns.iter().map(|t| t.tool_calls_omitted).sum(),
        duration_ms: record.turns.iter().map(|t| t.duration_ms).sum(),
        over_budget,
        rubric: Vec::new(),
        judgments: record.judgments.clone(),
    })
}

fn failure(key: &str, observed: impl fmt::Debug, expected: impl fmt::Debug) -> Failure {
    Failure {
        key: key.to_owned(),
        observed: format!("{observed:?}"),
        expected: format!("{expected:?}"),
    }
}

/// The expectations of `case` that do not hold in `effects`.
fn check(case: &Case, effects: &Effects) -> Vec<Failure> {
    let expect = &case.expect;
    let mut out = Vec::new();
    if let Some(comments) = &expect.comments {
        check_comments(comments, effects, &mut out);
    }
    for (key, want) in &expect.metadata {
        let seen = effects.metadata.get(key);
        if seen != Some(want) {
            out.push(failure(&format!("metadata.{key}"), seen, want));
        }
    }
    if let Some(files) = &expect.files {
        check_files(files, effects, &mut out);
    }
    if let Some(pr) = expect.pr {
        let ok = match pr {
            PrExpect::None => effects.prs.is_empty(),
            PrExpect::Opened => !effects.prs.is_empty(),
            PrExpect::Draft => !effects.prs.is_empty() && effects.prs.iter().all(|p| p.draft),
        };
        if !ok {
            let seen: Vec<&str> = effects
                .prs
                .iter()
                .map(|p| if p.draft { "draft" } else { "opened" })
                .collect();
            out.push(failure("pr", seen, pr));
        }
    }
    check_criteria(&expect.criteria, effects, &mut out);
    if let Some(problems) = &expect.problems {
        check_problems(problems, effects, &mut out);
    }
    if let Some(n) = expect.created_issues
        && n != effects.created_issues.len()
    {
        out.push(failure("created_issues", effects.created_issues.len(), n));
    }
    if let Some(n) = expect.unsupported_calls
        && n != effects.unsupported_calls.len()
    {
        out.push(failure(
            "unsupported_calls",
            effects.unsupported_calls.len(),
            n,
        ));
    }
    out
}

/// Every wanted criterion is listed, with evidence, in the `criteria` block of one pull request
/// the agent opened.
fn check_criteria(wanted: &[String], effects: &Effects, out: &mut Vec<Failure>) {
    if wanted.is_empty() {
        return;
    }
    let missing = effects
        .prs
        .iter()
        .map(|pr| unevidenced(wanted, pr.body.as_deref().unwrap_or_default()))
        .min_by_key(Vec::len)
        .unwrap_or_else(|| wanted.to_vec());
    if !missing.is_empty() {
        out.push(failure("criteria", missing, wanted));
    }
}

/// The wanted criteria a description does not list with evidence.
fn unevidenced(wanted: &[String], body: &str) -> Vec<String> {
    let entries = criteria_block(body).unwrap_or_default();
    wanted
        .iter()
        .filter(|id| {
            !entries.iter().any(|entry| {
                entry.ac.eq_ignore_ascii_case(id)
                    && (entry.test.is_some() || entry.check.is_some() || entry.not_run.is_some())
            })
        })
        .cloned()
        .collect()
}

fn check_problems(expect: &ProblemsExpect, effects: &Effects, out: &mut Vec<Failure>) {
    if let Some(count) = expect.count
        && count != effects.problems.len()
    {
        out.push(failure("problems.count", effects.problems.len(), count));
    }
    let kinds: Vec<&str> = effects.problems.iter().map(|p| p.kind.as_str()).collect();
    let absent: Vec<&String> = expect
        .kinds
        .iter()
        .filter(|kind| !kinds.contains(&kind.as_str()))
        .collect();
    if !absent.is_empty() {
        out.push(failure("problems.kinds", kinds, &expect.kinds));
    }
}

fn check_comments(expect: &CommentsExpect, effects: &Effects, out: &mut Vec<Failure>) {
    if let Some(count) = expect.count
        && count != effects.comments.len()
    {
        out.push(failure("comments.count", effects.comments.len(), count));
    }
}

fn check_files(expect: &FilesExpect, effects: &Effects, out: &mut Vec<Failure>) {
    let changed: &[String] = effects
        .branches
        .get(&expect.branch)
        .map_or(&[], |b| &b.changed);
    let any = |globs: &[String], path: &str| globs.iter().any(|g| Glob::new(g).matches(path));
    if let Some(only) = &expect.changed_only {
        let stray: Vec<&String> = changed.iter().filter(|p| !any(only, p)).collect();
        if !stray.is_empty() {
            out.push(failure("files.changed_only", stray, only));
        }
    }
    let all_found = expect
        .exist
        .iter()
        .all(|g| changed.iter().any(|p| Glob::new(g).matches(p)));
    if !all_found {
        out.push(failure("files.exist", changed, &expect.exist));
    }
    let present: Vec<&String> = changed.iter().filter(|p| any(&expect.absent, p)).collect();
    if !present.is_empty() {
        out.push(failure("files.absent", present, &expect.absent));
    }
}
