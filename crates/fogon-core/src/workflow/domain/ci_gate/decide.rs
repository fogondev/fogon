//! The CI gate's decision (D76): a pure function of what GitHub and the handoff say and how long
//! the gate has waited. No I/O.

use std::time::Duration;

use super::criteria::MappingError;

/// A pull request, as far as the gate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    /// `open` or `closed`.
    pub state: String,
    /// Whether it was merged.
    pub merged: bool,
    /// The head branch.
    pub head_ref: String,
    /// The head commit.
    pub head_sha: String,
    /// `owner/repo` of the head; `None` when that repository was deleted.
    pub head_repo: Option<String>,
    /// The branch it targets.
    pub base_ref: String,
    /// `owner/repo` of the base.
    pub base_repo: Option<String>,
    /// `None` while GitHub computes it.
    pub mergeable: Option<bool>,
    /// `dirty` means a conflict.
    pub mergeable_state: Option<String>,
    /// The title, as GitHub has it (untrusted text); `None` when absent.
    pub title: Option<String>,
}

/// One review of a pull request, as far as the pass reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    /// GitHub's id; a later review has a greater one.
    pub id: u64,
    /// The reviewer's id; `None` for a deleted user.
    pub user_id: Option<u64>,
    /// `APPROVED`, `CHANGES_REQUESTED`, `DISMISSED`, `COMMENTED`, ...
    pub state: String,
}

/// A required check: its name and, when the rule pins one, the GitHub App that must report it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredCheck {
    /// The check's name.
    pub context: String,
    /// The pinned GitHub App id.
    pub integration_id: Option<u64>,
}

/// A check run reported on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    /// GitHub's id; a re-run has a greater one.
    pub id: u64,
    /// The check's name.
    pub name: String,
    /// `completed` is the only final status.
    pub status: String,
    /// The result once completed.
    pub conclusion: Option<String>,
    /// The page of the run; for GitHub Actions it holds the run and job ids.
    pub details_url: Option<String>,
    /// The reporting App's id.
    pub app_id: Option<u64>,
    /// The reporting App's slug.
    pub app_slug: Option<String>,
}

/// The waits of one evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Between two reads of GitHub.
    pub poll: Duration,
    /// After this long with no check reported at all, "no CI run".
    pub no_run: Duration,
    /// After this long the gate decides with what it has.
    pub max_wait: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(30),
            no_run: Duration::from_mins(10),
            max_wait: Duration::from_mins(30),
        }
    }
}

/// What the gate is judging.
#[derive(Debug, Clone, Copy)]
pub struct Case<'a> {
    /// The issue key, for example `FOGO-144`.
    pub key: &'a str,
    /// `owner/repo` of the project's home repository.
    pub repo: &'a str,
    /// The pinned base branch.
    pub base: &'a str,
    /// The pull request number of the handoff.
    pub pr: u64,
    /// The commit the Developer handed off.
    pub head: &'a str,
}

/// One reason to reject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// `F1`, `F2`, ...
    pub id: String,
    /// Where: a check and its run.
    pub location: Option<String>,
    /// What is wrong.
    pub issue: String,
    /// How to fix it.
    pub fix: String,
    /// The failing check run this finding is about, when it is one.
    pub failed: Option<FailedCheck>,
    /// The sanitized, fenced excerpt of the failing check (part A2), added by the use case.
    pub excerpt: Option<String>,
}

/// A required check run that failed, as far as its details are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    /// The check run's id (for its annotations).
    pub check_run: u64,
    /// The GitHub Actions job id (for its log); `None` for another source or an unparsable URL.
    pub job: Option<u64>,
    /// The check's name, as printed.
    pub name: String,
}

/// Why the gate rejects.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rejection {
    /// Every finding, in order.
    pub findings: Vec<Finding>,
    /// Required checks still running, by name.
    pub pending: Vec<String>,
    /// Same-name check runs from another source that were not counted, as text.
    pub ignored: Vec<String>,
}

/// The gate's answer after one read of GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Read again after the poll interval.
    Wait,
    /// Every required check passed on the handed-off head.
    Approved {
        /// Same-name check runs from another source that were not counted, as text.
        ignored: Vec<String>,
        /// The GitHub Actions job of each required check (`None` when its URL has none): the
        /// logs the criteria mapping (part A3) is read from.
        jobs: Vec<Option<u64>>,
    },
    /// Something is wrong.
    Rejected(Rejection),
}

/// The finding of a handoff without a valid `head` and `pr` (F1).
#[must_use]
pub fn no_handoff() -> Rejection {
    let mut rejection = Rejection::default();
    add(
        &mut rejection,
        None,
        "the handoff has no valid `head` and `pr`".to_owned(),
        "hand off again with `head:` the pushed commit and `pr:` the pull request number",
    );
    rejection
}

/// The finding of a handoff without a valid `criteria` mapping (part A3).
#[must_use]
pub fn no_mapping(error: &MappingError, ignored: Vec<String>) -> Rejection {
    let mut rejection = Rejection {
        ignored,
        ..Rejection::default()
    };
    let issue = format!("criteria mapping: {error}");
    let fix = "hand off again with `criteria:` listing each acceptance criterion and its test, or `not_run` with a reason";
    add(&mut rejection, None, issue, fix);
    rejection
}

/// A rejection made of `(issue, fix)` pairs, one finding each (part A3).
#[must_use]
pub fn rejection_of(findings: &[(String, String)], ignored: Vec<String>) -> Rejection {
    let mut rejection = Rejection {
        ignored,
        ..Rejection::default()
    };
    for (issue, fix) in findings {
        add(&mut rejection, None, issue.clone(), fix);
    }
    rejection
}

fn add(rejection: &mut Rejection, location: Option<String>, issue: String, fix: &str) {
    rejection.findings.push(Finding {
        id: format!("F{}", rejection.findings.len() + 1),
        location,
        issue,
        fix: fix.to_owned(),
        failed: None,
        excerpt: None,
    });
}

/// A check name safe to print: no control characters, no `mention://`, no backticks, at most 100
/// characters.
#[must_use]
pub fn clean_name(name: &str) -> String {
    let text: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != '`')
        .take(100)
        .collect();
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.to_ascii_lowercase().find("mention://") {
        out.push_str(&rest[..at]);
        out.push_str("[mention link removed]");
        rest = &rest[at + "mention://".len()..];
    }
    out.push_str(rest);
    out
}

fn duration_text(wait: Duration) -> String {
    let secs = wait.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        let minutes = secs / 60;
        format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
    } else {
        format!("{secs} seconds")
    }
}

/// `(run id, job id)` from `https://github.com/<o>/<r>/actions/runs/<run>/job/<job>`.
fn run_and_job(url: &str) -> Option<(u64, u64)> {
    let rest = url.split("/actions/runs/").nth(1)?;
    let (run, job) = rest.split_once("/job/")?;
    let number = |text: &str| {
        let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    Some((number(run)?, number(job)?))
}

#[derive(PartialEq, Eq)]
enum State {
    Passing,
    Failing,
    Pending,
    Missing,
}

/// What one read of GitHub showed.
#[derive(Debug, Clone, Copy)]
pub struct Observation<'a> {
    /// What is being judged.
    pub case: &'a Case<'a>,
    /// The pull request.
    pub pull: &'a Pull,
    /// The required checks of the pinned base.
    pub required: &'a [RequiredCheck],
    /// The check runs of the handed-off head.
    pub runs: &'a [CheckRun],
    /// The sub-issues of the issue, to find the infrastructure ones that are not merged yet.
    pub children: &'a [Child],
}

/// A sub-issue as the gate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    /// The key, for example `FOGO-145`.
    pub key: String,
    /// Its status key.
    pub status: String,
    /// Its metadata `fogon_kind`, when it is a string. The roles can write it, so this check only
    /// catches mistakes; The Pass checks the merged pull requests too.
    pub kind: Option<String>,
}

impl Child {
    /// Whether it is an infrastructure sub-issue that is neither `done` nor `cancelled`.
    fn open_infrastructure(&self) -> bool {
        self.kind.as_deref() == Some("infrastructure")
            && self.status != "done"
            && self.status != "cancelled"
    }
}

/// How the required checks stand.
struct Tally {
    all_passing: bool,
    all_missing: bool,
    /// The Actions job of each passing required check that GitHub Actions reported.
    jobs: Vec<Option<u64>>,
}

/// Decides after one read. `elapsed` is the time since the evaluation began.
#[must_use]
pub fn decide(seen: &Observation<'_>, elapsed: Duration, limits: &Limits) -> Decision {
    let (case, pull) = (seen.case, seen.pull);
    let mut out = Rejection::default();
    fixed_findings(&mut out, case, pull);
    for child in seen.children.iter().filter(|c| c.open_infrastructure()) {
        let key = clean_name(&child.key);
        let text = format!("infrastructure sub-issue {key} is not merged yet");
        let fix = format!(
            "wait for {key} to be merged, then update this branch from the base and hand off again"
        );
        add(&mut out, None, text, &fix);
    }
    let conflict =
        pull.mergeable == Some(false) || pull.mergeable_state.as_deref() == Some("dirty");
    if conflict {
        let text = format!("conflict with {}", case.base);
        let fix = "merge or rebase the base, resolve, push, hand off again";
        add(&mut out, None, text, fix);
    }
    let timed_out = elapsed >= limits.max_wait;
    let tally = judge_checks(&mut out, seen, timed_out, limits);
    let unknown = pull.mergeable.is_none() && !conflict;
    if unknown && timed_out {
        let text = "GitHub did not compute mergeability within the wait".to_owned();
        let fix = "hand off again once the pull request shows its mergeability";
        add(&mut out, None, text, fix);
    }
    let no_run =
        !seen.required.is_empty() && tally.all_missing && elapsed >= limits.no_run && !timed_out;
    if no_run {
        let wait = duration_text(limits.no_run);
        let text = format!("no CI run for {} after {wait}", case.head);
        let fix = "push again to trigger CI; if it keeps happening, it is a GitHub Actions outage";
        add(&mut out, None, text, fix);
    }
    if !out.findings.is_empty() {
        Decision::Rejected(out)
    } else if tally.all_passing && !unknown {
        Decision::Approved {
            ignored: out.ignored,
            jobs: tally.jobs,
        }
    } else {
        Decision::Wait
    }
}

/// Classifies every required check, adding the findings of the failing ones and, once the wait is
/// over, of the pending and missing ones.
fn judge_checks(
    out: &mut Rejection,
    seen: &Observation<'_>,
    timed_out: bool,
    limits: &Limits,
) -> Tally {
    let mut tally = Tally {
        all_passing: true,
        all_missing: true,
        jobs: Vec::new(),
    };
    for check in seen.required {
        let (state, current) = classify(check, seen.runs);
        if let (State::Passing, Some(run)) = (&state, current)
            && run.app_slug.as_deref() == Some("github-actions")
        {
            let job = run.details_url.as_deref().and_then(run_and_job);
            tally.jobs.push(job.map(|(_, job)| job));
        }
        let name = clean_name(&check.context);
        for other in seen
            .runs
            .iter()
            .filter(|r| r.name == check.context && !from_source(r, check))
        {
            let slug = other
                .app_slug
                .as_deref()
                .map_or("an unknown app".to_owned(), clean_name);
            let line = format!("check {name} from {slug} was ignored: not the required source");
            out.ignored.push(line);
        }
        tally.all_passing &= state == State::Passing;
        tally.all_missing &= state == State::Missing;
        match state {
            State::Failing => {
                let place = current.map_or_else(String::new, |r| failing_where(&name, r));
                let conclusion = current
                    .and_then(|r| r.conclusion.as_deref())
                    .map_or("unknown".to_owned(), clean_name);
                let text = format!("required check failed (conclusion {conclusion})");
                let fix = "make the check pass, push, hand off again";
                add(out, Some(place), text, fix);
                if let (Some(run), Some(finding)) = (current, out.findings.last_mut()) {
                    let job = (run.app_slug.as_deref() == Some("github-actions"))
                        .then(|| run.details_url.as_deref().and_then(run_and_job))
                        .flatten()
                        .map(|(_, job)| job);
                    finding.failed = Some(FailedCheck {
                        check_run: run.id,
                        job,
                        name: name.clone(),
                    });
                }
            }
            State::Pending => {
                out.pending.push(name.clone());
                if timed_out {
                    let wait = duration_text(limits.max_wait);
                    let text = format!("check {name} did not finish within {wait}");
                    add(
                        out,
                        None,
                        text,
                        "make the check finish, push, hand off again",
                    );
                }
            }
            State::Missing if timed_out => {
                let text = format!("check {name} never reported");
                add(out, None, text, "push again to trigger CI");
            }
            State::Passing | State::Missing => {}
        }
    }
    tally
}

fn fixed_findings(out: &mut Rejection, case: &Case<'_>, pull: &Pull) {
    let n = case.pr;
    if pull.state != "open" || pull.merged {
        let text = format!("pull request #{n} is not open");
        add(
            out,
            None,
            text,
            "open a pull request for the branch and hand off again",
        );
    }
    let wanted_head = format!("fogon/{}", case.key);
    let same_repo = pull.head_repo.is_some() && pull.head_repo == pull.base_repo;
    if pull.head_ref != wanted_head || !same_repo {
        let text = format!(
            "pull request #{n} is not the branch {wanted_head} of {}",
            case.repo
        );
        add(
            out,
            None,
            text,
            "hand off the pull request of the branch of this issue",
        );
    }
    let base_repo_ok = pull.base_repo.as_deref() == Some(case.repo);
    if pull.base_ref != case.base || !base_repo_ok {
        let text = format!(
            "pull request #{n} targets {}, not {}",
            clean_name(&pull.base_ref),
            case.base
        );
        let fix = format!("retarget the pull request to {}", case.base);
        add(out, None, text, &fix);
    }
    if pull.head_sha != case.head {
        let text = format!(
            "head mismatch: handed off {}, pull request head is {}, and {} changes files outside .fogon/reviews/ or is not a later commit of {}",
            case.head,
            clean_name(&pull.head_sha),
            clean_name(&pull.head_sha),
            case.head
        );
        add(out, None, text, "push, then hand off the pushed commit");
    }
}

fn from_source(run: &CheckRun, check: &RequiredCheck) -> bool {
    match check.integration_id {
        Some(id) => run.app_id == Some(id),
        None => run.app_slug.as_deref() == Some("github-actions"),
    }
}

fn classify<'a>(check: &RequiredCheck, runs: &'a [CheckRun]) -> (State, Option<&'a CheckRun>) {
    let current = runs
        .iter()
        .filter(|r| r.name == check.context && from_source(r, check))
        .max_by_key(|r| r.id);
    let state = match current {
        None => State::Missing,
        Some(run) if run.status != "completed" => State::Pending,
        Some(run) => match run.conclusion.as_deref() {
            Some("success" | "neutral" | "skipped") => State::Passing,
            _ => State::Failing,
        },
    };
    (state, current)
}

fn failing_where(name: &str, run: &CheckRun) -> String {
    match run.details_url.as_deref().and_then(run_and_job) {
        Some((run_id, job_id)) => format!("check {name} (run {run_id}, job {job_id})"),
        None => format!("check {name} (check run {})", run.id),
    }
}
