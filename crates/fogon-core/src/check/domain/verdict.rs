//! The final verdict of a pull request (D102, `fogon check`): the required checks of its head,
//! the conflict state and every done criterion mapped to evidence, as one answer. A pure function
//! of what GitHub shows; the wait for pending checks is the caller's.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::Serialize;

use super::body::{BlockError, Entry, criteria_block};
use super::criteria::{
    Covers, Criterion, EntryError, LogRead, MappingError, Proof, RawCriterion, check_mapping,
    safe_id,
};
use super::criteria::{parse_mapping, valid_ac};
use super::decide::{
    CheckRun, Pull, RequiredCheck, State, classify, clean_name, from_source, run_and_job,
};

/// The one answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Everything holds.
    Pass,
    /// Something is wrong: it needs a change.
    Fail,
    /// Nothing is wrong yet, but a check or GitHub has not finished.
    Pending,
}

impl Outcome {
    /// The word the contract and the CLI use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Pending => "pending",
        }
    }
}

/// How a required check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// Completed well.
    Passing,
    /// Completed badly.
    Failing,
    /// Running.
    Pending,
    /// Not reported yet.
    Missing,
}

impl From<State> for CheckState {
    fn from(state: State) -> Self {
        match state {
            State::Passing => Self::Passing,
            State::Failing => Self::Failing,
            State::Pending => Self::Pending,
            State::Missing => Self::Missing,
        }
    }
}

impl CheckState {
    /// The word the table prints.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Passing => "passing",
            Self::Failing => "failing",
            Self::Pending => "pending",
            Self::Missing => "not reported",
        }
    }
}

/// One check of the head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckLine {
    /// The check's name.
    pub name: String,
    /// How it stands.
    pub state: CheckState,
}

/// Whether the head merges cleanly into the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mergeability {
    /// No conflict.
    Clean,
    /// A conflict with the base.
    Conflict,
    /// GitHub has not computed it yet.
    Unknown,
}

/// What covers a criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// A test seen passing in a required check.
    Test,
    /// A check that passed on the head.
    Check,
    /// Nothing automated: the reason.
    NotRun,
}

/// The evidence a criterion names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Evidence {
    /// Its kind.
    pub kind: EvidenceKind,
    /// The test (`<binary> <name>`), the check's name, or the reason.
    pub text: String,
}

/// What the evidence showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// The test or check passed.
    Passed,
    /// The test or check failed.
    Failed,
    /// The test did not run or the check never reported.
    Missing,
    /// The checks that could prove it have not finished.
    Pending,
    /// The logs that could prove it were unreadable or not trustworthy.
    Unverified,
    /// Declared not covered by an automated test; the human confirms.
    NotRun,
    /// The entry itself is malformed, or the criterion has no entry.
    Invalid,
}

impl Standing {
    /// The word the table prints.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Missing => "did not run",
            Self::Pending => "pending",
            Self::Unverified => "could not be verified",
            Self::NotRun => "not run",
            Self::Invalid => "invalid",
        }
    }
}

/// One row of the criteria table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CriterionLine {
    /// `AC1`, `DC1`, ...
    pub id: String,
    /// The text of a default done criterion (`DCn`); `None` for a task criterion.
    pub text: Option<String>,
    /// What covers it; `None` when nothing was named.
    pub evidence: Option<Evidence>,
    /// What the evidence showed.
    pub result: Standing,
}

/// One reason the verdict is not a pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// What is wrong.
    pub issue: String,
    /// How to fix it.
    pub fix: String,
}

/// The final verdict of one pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verdict {
    /// `pass`, `fail` or `pending`.
    pub outcome: Outcome,
    /// `owner/name`.
    pub repo: String,
    /// The pull request number.
    pub number: u64,
    /// The page of the pull request.
    pub url: String,
    /// The title, cleaned (untrusted text).
    pub title: Option<String>,
    /// The head commit.
    pub head_sha: String,
    /// The required checks (or every check when the base requires none).
    pub checks: Vec<CheckLine>,
    /// Whether the head merges cleanly.
    pub mergeability: Mergeability,
    /// Every criterion with its evidence.
    pub criteria: Vec<CriterionLine>,
    /// Why it fails: each with its fix.
    pub problems: Vec<Problem>,
    /// What it still waits for, when it is pending.
    pub waiting_on: Vec<String>,
}

/// What the judgment reads.
#[derive(Debug, Clone, Copy)]
pub struct Judging<'a> {
    /// `owner/name` of the repository.
    pub repo: &'a str,
    /// The pull request number.
    pub number: u64,
    /// The branch it must target.
    pub base: &'a str,
    /// The pull request.
    pub pull: &'a Pull,
    /// The required checks of the base; none means every check run counts.
    pub required: &'a [RequiredCheck],
    /// The check runs of the head.
    pub runs: &'a [CheckRun],
    /// The project's default done criteria, in order: `DC1` is the first.
    pub done_criteria: &'a [String],
    /// The logs of [`log_jobs`], in the same order.
    pub logs: &'a [LogRead<'a>],
}

/// The checks that count: the required ones, or every check run (latest per name) when the base
/// requires none.
fn counted(required: &[RequiredCheck], runs: &[CheckRun]) -> Vec<RequiredCheck> {
    if !required.is_empty() {
        return required.to_vec();
    }
    let mut seen = BTreeSet::new();
    let mut by_newest: Vec<&CheckRun> = runs.iter().collect();
    by_newest.sort_by_key(|run| std::cmp::Reverse(run.id));
    by_newest
        .into_iter()
        .filter(|run| seen.insert((run.name.clone(), run.app_id)))
        .map(|run| RequiredCheck {
            context: run.name.clone(),
            integration_id: run.app_id,
        })
        .collect()
}

/// The GitHub Actions jobs of the completed counted checks: the logs the tests are read from, at
/// most 20.
#[must_use]
pub fn log_jobs(required: &[RequiredCheck], runs: &[CheckRun]) -> Vec<u64> {
    counted(required, runs)
        .iter()
        .filter_map(|check| match classify(check, runs) {
            (State::Passing | State::Failing, Some(run))
                if run.app_slug.as_deref() == Some("github-actions") =>
            {
                run.details_url
                    .as_deref()
                    .and_then(run_and_job)
                    .map(|(_, job)| job)
            }
            _ => None,
        })
        .take(20)
        .collect()
}

/// Whether the description names a test, so the logs are worth reading.
#[must_use]
pub fn needs_logs(pull: &Pull) -> bool {
    pull.body
        .as_deref()
        .and_then(|body| criteria_block(body).ok())
        .is_some_and(|entries| entries.iter().any(|entry| entry.test.is_some()))
}

/// A criterion of the block, before it meets the logs and the checks.
enum Planned {
    Bad(String),
    Test(Criterion),
    Check(String),
    NotRun,
}

const BAD_ID: &str =
    "the id must be `AC<n>` (a task criterion) or `DC<n>` (a default done criterion)";

fn plan(entry: &Entry) -> (Option<Evidence>, Planned) {
    let named = [&entry.test, &entry.check, &entry.not_run]
        .iter()
        .filter(|slot| slot.is_some())
        .count();
    if entry.repeated || named != 1 {
        let issue = if entry.repeated {
            "repeats a key"
        } else if named == 0 {
            "names no evidence: give `test`, `check` or `not_run`"
        } else {
            "names more than one evidence: give only one of `test`, `check`, `not_run`"
        };
        return (None, Planned::Bad(issue.to_owned()));
    }
    if entry.check.is_some() && !valid_ac(&entry.ac) {
        return (None, Planned::Bad(BAD_ID.to_owned()));
    }
    if let Some(name) = &entry.check {
        let name = clean_name(name);
        let evidence = Evidence {
            kind: EvidenceKind::Check,
            text: name.clone(),
        };
        let planned = if name.trim().is_empty() {
            Planned::Bad("names an empty check".to_owned())
        } else {
            Planned::Check(name)
        };
        return (Some(evidence), planned);
    }
    let raw = RawCriterion {
        ac: entry.ac.clone(),
        test: entry.test.clone(),
        not_run: entry.not_run.clone(),
        repeated: false,
    };
    let kind = if entry.test.is_some() {
        EvidenceKind::Test
    } else {
        EvidenceKind::NotRun
    };
    let text = entry
        .test
        .as_deref()
        .or(entry.not_run.as_deref())
        .map_or_else(String::new, clean_name);
    let evidence = Some(Evidence { kind, text });
    match parse_mapping(&[raw]) {
        Ok(mut list) => match list.pop() {
            Some(criterion) if matches!(criterion.covers, Covers::Test { .. }) => {
                (evidence, Planned::Test(criterion))
            }
            Some(_) => (evidence, Planned::NotRun),
            None => (evidence, Planned::Bad("is empty".to_owned())),
        },
        Err(MappingError::Entry {
            reason: EntryError::BadAc,
            ..
        }) => (evidence, Planned::Bad(BAD_ID.to_owned())),
        Err(MappingError::Entry { reason, .. }) => {
            (evidence, Planned::Bad(reason.message().to_owned()))
        }
        Err(error) => (evidence, Planned::Bad(error.to_string())),
    }
}

fn state_of(check: &RequiredCheck, runs: &[CheckRun]) -> State {
    classify(check, runs).0
}

/// The verdict. See the module's notes: a problem anywhere is `fail`, even while other checks
/// run; `pending` only when nothing is wrong and something has not finished.
#[must_use]
pub fn judge(input: &Judging<'_>) -> Verdict {
    let mut verdict = Verdict {
        outcome: Outcome::Pass,
        repo: input.repo.to_owned(),
        number: input.number,
        url: format!("https://github.com/{}/pull/{}", input.repo, input.number),
        title: input.pull.title.as_deref().map(clean_name),
        head_sha: clean_name(&input.pull.head_sha),
        checks: Vec::new(),
        mergeability: Mergeability::Unknown,
        criteria: Vec::new(),
        problems: Vec::new(),
        waiting_on: Vec::new(),
    };
    pull_problems(&mut verdict, input);
    let counted = counted(input.required, input.runs);
    let mut checks_settled = true;
    for check in &counted {
        let state = state_of(check, input.runs);
        let name = clean_name(&check.context);
        match state {
            State::Failing => verdict.problems.push(Problem {
                issue: format!("required check {name} failed"),
                fix: "make the check pass, push, run `fogon check` again".to_owned(),
            }),
            State::Pending => verdict.waiting_on.push(format!("check {name} is running")),
            State::Missing => verdict
                .waiting_on
                .push(format!("check {name} has not reported")),
            State::Passing => {}
        }
        checks_settled &= state == State::Passing;
        verdict.checks.push(CheckLine {
            name,
            state: state.into(),
        });
    }
    if counted.is_empty() {
        verdict
            .waiting_on
            .push("no check has reported on the head yet".to_owned());
    }
    verdict.mergeability = mergeability(input.pull);
    match verdict.mergeability {
        Mergeability::Conflict => verdict.problems.push(Problem {
            issue: format!("conflict with {}", input.base),
            fix: "merge or rebase the base, resolve, push, run `fogon check` again".to_owned(),
        }),
        Mergeability::Unknown => verdict
            .waiting_on
            .push("GitHub has not computed the mergeability".to_owned()),
        Mergeability::Clean => {}
    }
    criteria(&mut verdict, input, checks_settled);
    verdict.outcome = if !verdict.problems.is_empty() {
        Outcome::Fail
    } else if !verdict.waiting_on.is_empty() {
        Outcome::Pending
    } else {
        Outcome::Pass
    };
    verdict
}

fn mergeability(pull: &Pull) -> Mergeability {
    if pull.mergeable == Some(false) || pull.mergeable_state.as_deref() == Some("dirty") {
        Mergeability::Conflict
    } else if pull.mergeable == Some(true) {
        Mergeability::Clean
    } else {
        Mergeability::Unknown
    }
}

fn pull_problems(verdict: &mut Verdict, input: &Judging<'_>) {
    let (pull, n) = (input.pull, input.number);
    if pull.merged {
        verdict.problems.push(Problem {
            issue: format!("pull request #{n} is already merged"),
            fix: "nothing to check: the work is in the base".to_owned(),
        });
    } else if pull.state != "open" {
        verdict.problems.push(Problem {
            issue: format!("pull request #{n} is not open"),
            fix: "open a pull request for the branch and run `fogon check` on it".to_owned(),
        });
    }
    let same = |side: &Option<String>| {
        side.as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case(input.repo))
    };
    if !same(&pull.head_repo) || !same(&pull.base_repo) {
        verdict.problems.push(Problem {
            issue: format!("pull request #{n} is not a branch of {}", input.repo),
            fix: "push the branch to the project's repository, not to a fork".to_owned(),
        });
    }
    if pull.base_ref != input.base {
        verdict.problems.push(Problem {
            issue: format!(
                "pull request #{n} targets {}, not {}",
                clean_name(&pull.base_ref),
                input.base
            ),
            fix: format!("retarget the pull request to {}", input.base),
        });
    }
}

/// Fills the criteria table and its problems.
fn criteria(verdict: &mut Verdict, input: &Judging<'_>, checks_settled: bool) {
    let entries = match input.pull.body.as_deref().map(criteria_block) {
        Some(Ok(entries)) => entries,
        Some(Err(error)) => {
            block_problem(verdict, error);
            Vec::new()
        }
        None => {
            block_problem(verdict, BlockError::Missing);
            Vec::new()
        }
    };
    let planned: Vec<(&Entry, Option<Evidence>, Planned)> = entries
        .iter()
        .map(|entry| {
            let (evidence, planned) = plan(entry);
            (entry, evidence, planned)
        })
        .collect();
    // Test criteria are judged together against the logs.
    let tests: Vec<Criterion> = planned
        .iter()
        .filter_map(|(_, _, p)| match p {
            Planned::Test(criterion) => Some(criterion.clone()),
            _ => None,
        })
        .collect();
    let report = check_mapping(&tests, input.logs);
    let mut proofs = report.rows.iter();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (index, (entry, evidence, planned)) in planned.iter().enumerate() {
        let id = clean_name(&entry.ac);
        let mut result = match planned {
            Planned::Bad(why) => {
                let shown = if valid_ac(&entry.ac) {
                    id.clone()
                } else {
                    format!("entry {} (`{}`)", index + 1, safe_id(&entry.ac))
                };
                verdict.problems.push(Problem {
                    issue: format!("criterion {shown}: {why}"),
                    fix: "fix the `criteria` block of the pull request description".to_owned(),
                });
                Standing::Invalid
            }
            Planned::NotRun => Standing::NotRun,
            Planned::Check(name) => check_result(verdict, input, &id, name),
            Planned::Test(criterion) => {
                let proof = proofs.next().map(|row| row.result);
                test_result(verdict, &id, criterion, proof, checks_settled)
            }
        };
        if !seen.insert(id.clone()) {
            verdict.problems.push(Problem {
                issue: format!("criterion {id} appears twice"),
                fix: "list each criterion once".to_owned(),
            });
            result = Standing::Invalid;
        }
        verdict.criteria.push(CriterionLine {
            text: done_text(&id, input.done_criteria),
            id,
            evidence: evidence.clone(),
            result,
        });
    }
    missing_done_criteria(verdict, input, &seen);
}

fn done_text(id: &str, done: &[String]) -> Option<String> {
    let n: usize = id.strip_prefix("DC")?.parse().ok()?;
    done.get(n.checked_sub(1)?).map(|text| clean_name(text))
}

fn missing_done_criteria(verdict: &mut Verdict, input: &Judging<'_>, seen: &BTreeSet<String>) {
    for (index, text) in input.done_criteria.iter().enumerate() {
        let id = format!("DC{}", index + 1);
        if seen.contains(&id) {
            continue;
        }
        verdict.problems.push(Problem {
            issue: format!("done criterion {id} (\"{}\") has no evidence", clean_name(text)),
            fix: format!("add `- ac: {id}` with a `test`, a `check` or a `not_run` reason to the `criteria` block"),
        });
        verdict.criteria.push(CriterionLine {
            id,
            text: Some(clean_name(text)),
            evidence: None,
            result: Standing::Invalid,
        });
    }
}

fn block_problem(verdict: &mut Verdict, error: BlockError) {
    verdict.problems.push(Problem {
        issue: error.to_string(),
        fix: "list each criterion of the task and each default done criterion under a ```criteria fence in the pull request description"
            .to_owned(),
    });
}

fn check_result(verdict: &mut Verdict, input: &Judging<'_>, id: &str, name: &str) -> Standing {
    let wanted = RequiredCheck {
        context: name.to_owned(),
        integration_id: input
            .required
            .iter()
            .find(|required| required.context == name)
            .and_then(|required| required.integration_id),
    };
    let trusted = |run: &CheckRun| from_source(run, &wanted);
    let known = input
        .runs
        .iter()
        .any(|run| run.name == name && trusted(run));
    if !known {
        verdict.problems.push(Problem {
            issue: format!("criterion {id}: check {name} never reported on the head"),
            fix: "name a check that runs on the pull request, or fix the check's name".to_owned(),
        });
        return Standing::Missing;
    }
    match state_of(&wanted, input.runs) {
        State::Passing => Standing::Passed,
        State::Failing => {
            verdict.problems.push(Problem {
                issue: format!("criterion {id}: check {name} failed"),
                fix: "make the check pass, push, run `fogon check` again".to_owned(),
            });
            Standing::Failed
        }
        State::Pending | State::Missing => Standing::Pending,
    }
}

fn test_result(
    verdict: &mut Verdict,
    id: &str,
    criterion: &Criterion,
    proof: Option<Proof>,
    checks_settled: bool,
) -> Standing {
    let Covers::Test { binary, name } = &criterion.covers else {
        return Standing::Invalid;
    };
    let test = format!("{binary} {name}");
    match proof {
        Some(Proof::Passed) => Standing::Passed,
        Some(Proof::Failed) => {
            verdict.problems.push(Problem {
                issue: format!("criterion {id}: test {test} failed"),
                fix: "make the test pass, push, run `fogon check` again".to_owned(),
            });
            Standing::Failed
        }
        _ if !checks_settled => Standing::Pending,
        Some(Proof::Unverified) => {
            verdict.problems.push(Problem {
                issue: format!("criterion {id}: test {test} could not be verified from the logs"),
                fix: "make sure the logs of the required checks are readable and complete (nextest's Starting and Summary lines), push, run `fogon check` again".to_owned(),
            });
            Standing::Unverified
        }
        _ => {
            verdict.problems.push(Problem {
                issue: format!("criterion {id}: test {test} did not run in the required checks"),
                fix: "make the test run in a required check (it may be renamed, ignored or behind a feature CI does not enable), push, run `fogon check` again".to_owned(),
            });
            Standing::Missing
        }
    }
}

impl Verdict {
    /// The verdict as a readable table: the pull request, the checks, the merge state, the
    /// criteria and what to fix.
    #[must_use]
    pub fn table(&self) -> String {
        let mut out = String::new();
        let title = self.title.as_deref().unwrap_or("untitled");
        let head: String = self.head_sha.chars().take(7).collect();
        let _ = writeln!(out, "{}#{} at {head}: {title}", self.repo, self.number);
        let _ = writeln!(out, "Verdict: {}\n", self.outcome.as_str().to_uppercase());
        let width = self.checks.iter().map(|c| c.name.len()).max().unwrap_or(0);
        let _ = writeln!(out, "Checks");
        for check in &self.checks {
            let state = check.state.label();
            let _ = writeln!(out, "  {:<width$}  {state}", check.name);
        }
        if self.checks.is_empty() {
            let _ = writeln!(out, "  none reported");
        }
        let merge = match self.mergeability {
            Mergeability::Clean => "no conflict",
            Mergeability::Conflict => "CONFLICT with the base",
            Mergeability::Unknown => "not computed yet",
        };
        let _ = writeln!(out, "\nMerge: {merge}\n");
        let _ = writeln!(out, "Criteria");
        let id_width = self.criteria.iter().map(|c| c.id.len()).max().unwrap_or(0);
        for line in &self.criteria {
            let evidence = match &line.evidence {
                Some(Evidence {
                    kind: EvidenceKind::Test,
                    text,
                }) => format!("test {text}"),
                Some(Evidence {
                    kind: EvidenceKind::Check,
                    text,
                }) => format!("check {text}"),
                Some(Evidence {
                    kind: EvidenceKind::NotRun,
                    text,
                }) => format!("not run: {text}"),
                None => "no evidence".to_owned(),
            };
            let result = line.result.label();
            let _ = writeln!(out, "  {:<id_width$}  {evidence}  [{result}]", line.id);
        }
        if self.criteria.is_empty() {
            let _ = writeln!(out, "  none listed");
        }
        if !self.problems.is_empty() {
            let _ = writeln!(out, "\nFix");
            for problem in &self.problems {
                let _ = writeln!(out, "  - {}: {}", problem.issue, problem.fix);
            }
        }
        if !self.waiting_on.is_empty() {
            let _ = writeln!(out, "\nWaiting on");
            for what in &self.waiting_on {
                let _ = writeln!(out, "  - {what}");
            }
        }
        out
    }
}
