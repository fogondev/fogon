//! The CI gate of the `integration` step (D76): waits for the required checks of the handed-off
//! head, judges the pull request and writes the verdict, with no LLM.

use std::time::Duration;

use async_trait::async_trait;

use crate::factory::application::OrchestratorError;
use crate::factory::domain::RemoteId;
use crate::workflow::domain::ci_gate::{
    APPROVED_STATUS, Annotation, Case, CheckRun, Child, Comparison, Covers, CriteriaReport,
    Criterion, Decision, Handoff, JobLog, Limits, LogRead, MappingError, Observation, Outcome,
    Pull, REJECT_LIMIT, Rejection, RejectsMetadata, RequiredCheck, Review, VerdictFacts,
    check_mapping, decide, error_note, excerpt, newest_handoff, next_count, no_handoff, no_mapping,
    rejection_of, rejections_in, reviews_only, verdict_comment,
};
use crate::workflow::domain::{IssueRef, IssueThread};

/// Why a read of GitHub gave no answer. Never carries GitHub's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("GitHub could not be read")]
pub struct ForgeError;

/// GitHub's reads of the gate (`.fogon/contracts/github.yaml`). `repo` is `owner/repo`.
#[async_trait]
pub trait Forge: Send + Sync {
    /// The pull request, or `None` when it does not exist.
    async fn pull(&self, repo: &str, number: u64) -> Result<Option<Pull>, ForgeError>;
    /// The required checks of the rules that apply to `branch`.
    async fn required_checks(
        &self,
        repo: &str,
        branch: &str,
    ) -> Result<Vec<RequiredCheck>, ForgeError>;
    /// Every check run of a commit.
    async fn check_runs(&self, repo: &str, sha: &str) -> Result<Vec<CheckRun>, ForgeError>;
    /// The annotations of one check run (at most 50).
    async fn annotations(&self, repo: &str, check_run: u64) -> Result<Vec<Annotation>, ForgeError>;
    /// The plain-text log of a GitHub Actions job, up to 4 MiB; `None` when expired or not
    /// available.
    async fn job_log(&self, repo: &str, job: u64) -> Result<Option<String>, ForgeError>;
    /// The comparison of `base` and `head` (both 40-character SHAs); `None` when GitHub does
    /// not know one of them. Read only to apply the reviews-only rule (D84).
    async fn compare(
        &self,
        repo: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<Comparison>, ForgeError>;
    /// The reviews of a pull request, every page (at most 1,000); used by the pass, not the gate.
    async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ForgeError>;
}

/// An issue as the gate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateIssue {
    /// The orchestrator's ID.
    pub id: RemoteId,
    /// The key, for example `FOGO-144`.
    pub key: String,
    /// Its status key.
    pub status: String,
    /// Its project.
    pub project_id: Option<String>,
    /// `fogon_rejects_integration`.
    pub rejects: RejectsMetadata,
}

/// The run's reads and writes in Multica (contract `multica.yaml` 1.5.0), with the run's token.
#[async_trait]
pub trait GateIssues: Send + Sync {
    /// The issue the run works on.
    async fn run_issue(
        &self,
        agent: &RemoteId,
        run: &RemoteId,
    ) -> Result<IssueRef, OrchestratorError>;
    /// The issue, with its metadata.
    async fn issue(&self, id: &RemoteId) -> Result<GateIssue, OrchestratorError>;
    /// Its sub-issues.
    async fn children(&self, id: &RemoteId) -> Result<Vec<Child>, OrchestratorError>;
    /// Its comments, oldest first.
    async fn thread(&self, id: &RemoteId) -> Result<IssueThread, OrchestratorError>;
    /// Posts a top-level comment.
    async fn post_comment(&self, id: &RemoteId, text: &str) -> Result<(), OrchestratorError>;
    /// Moves the issue to a status.
    async fn set_status(&self, id: &RemoteId, status: &str) -> Result<(), OrchestratorError>;
    /// Sets `fogon_rejects_integration` or `fogon_resume_status`.
    async fn set_metadata(
        &self,
        id: &RemoteId,
        key: &str,
        value: &str,
    ) -> Result<(), OrchestratorError>;
    /// Assigns the issue to an agent.
    async fn assign_agent(&self, id: &RemoteId, agent: &RemoteId) -> Result<(), OrchestratorError>;
}

/// Time, so a test does not wait.
#[async_trait]
pub trait Clock: Send + Sync {
    /// Time since the evaluation began.
    fn elapsed(&self) -> Duration;
    /// Waits.
    async fn sleep(&self, wait: Duration);
}

/// One evaluation at a time per issue.
pub trait GateLock: Send + Sync {
    /// Takes the issue's lock without waiting: `Ok(None)` when another evaluation holds it. The
    /// lock is held while the returned guard lives.
    ///
    /// # Errors
    /// A reason when the lock cannot be taken at all.
    fn try_lock(&self, issue: &RemoteId) -> Result<Option<Box<dyn Send>>, String>;
}

/// What the gate talks to.
pub struct CiGatePorts<'a> {
    /// GitHub.
    pub forge: &'a dyn Forge,
    /// Multica.
    pub issues: &'a dyn GateIssues,
    /// Time.
    pub clock: &'a dyn Clock,
    /// The per-issue lock.
    pub lock: &'a dyn GateLock,
    /// One diagnostic line (stderr). Never given a token or a body.
    pub log: &'a (dyn Fn(&str) + Send + Sync),
}

/// A project the gate is set up for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedProject {
    /// Its Multica project ID.
    pub project_id: String,
    /// `owner/repo` of its home repository.
    pub repo: String,
    /// The branch pull requests must target.
    pub base: String,
}

/// The gate's settings, from the hook's arguments.
#[derive(Debug, Clone)]
pub struct CiGateConfig {
    /// The projects with a CI gate.
    pub projects: Vec<PinnedProject>,
    /// The Chief of Staff's agent, who gets the issue at the limit and on a gate error.
    pub chief_of_staff: RemoteId,
    /// The waits.
    pub limits: Limits,
}

/// How an evaluation ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    /// The issue was not in `integration`: nothing was written.
    NotInIntegration,
    /// Another evaluation holds the issue's lock: nothing was written.
    Busy,
    /// The issue moved during the evaluation: nothing was written.
    Moved,
    /// Approved and moved to `qa_review`.
    Approved,
    /// Rejected and moved back; `blocked` at the D19 limit.
    Rejected {
        /// The counter after this rejection.
        rejections: u32,
        /// Whether the limit was reached.
        blocked: bool,
    },
    /// The gate could not decide; the Chief of Staff has the issue.
    GateError(String),
    /// A write to Multica failed; the issue stays where the last write left it.
    WriteFailed(String),
}

impl GateOutcome {
    /// One line for the hook's block reason.
    #[must_use]
    pub fn reason(&self) -> String {
        match self {
            Self::NotInIntegration => "issue is not in integration".to_owned(),
            Self::Busy => "another evaluation of this issue is running".to_owned(),
            Self::Moved => "issue moved during the evaluation".to_owned(),
            Self::Approved => format!("approved, moved to {APPROVED_STATUS}"),
            Self::Rejected {
                rejections,
                blocked: false,
            } => format!("rejected ({rejections} of {REJECT_LIMIT}), moved back"),
            Self::Rejected { blocked: true, .. } => {
                "rejected, limit reached, blocked for the Chief of Staff".to_owned()
            }
            Self::GateError(reason) => format!("could not decide: {reason}"),
            Self::WriteFailed(reason) => format!("could not write the result: {reason}"),
        }
    }
}

/// Evaluates the issue the run `task` of `agent` works on, once.
pub async fn run_integration_gate(
    ports: &CiGatePorts<'_>,
    config: &CiGateConfig,
    agent: &RemoteId,
    task: &RemoteId,
) -> GateOutcome {
    let Ok(found) = ports.issues.run_issue(agent, task).await else {
        (ports.log)("the run's issue cannot be read");
        return GateOutcome::GateError("the run's issue cannot be read".to_owned());
    };
    let Ok(issue) = ports.issues.issue(&found.id).await else {
        let reason = "the issue cannot be read";
        return fail(ports, config, &found.id, &found.key, reason).await;
    };
    if issue.status != "integration" {
        return GateOutcome::NotInIntegration;
    }
    let _guard = match ports.lock.try_lock(&issue.id) {
        Ok(Some(guard)) => guard,
        Ok(None) => return GateOutcome::Busy,
        Err(reason) => {
            (ports.log)(&reason);
            return GateOutcome::GateError("the lock cannot be taken".to_owned());
        }
    };
    evaluate(ports, config, agent, &issue).await
}

async fn evaluate(
    ports: &CiGatePorts<'_>,
    config: &CiGateConfig,
    agent: &RemoteId,
    issue: &GateIssue,
) -> GateOutcome {
    let stop = |reason: &'static str| fail(ports, config, &issue.id, &issue.key, reason);
    let project = config
        .projects
        .iter()
        .find(|p| issue.project_id.as_deref() == Some(p.project_id.as_str()));
    let Some(project) = project else {
        return stop("project not set up for the CI gate").await;
    };
    let thread = match ports.issues.thread(&issue.id).await {
        Ok(thread) if !thread.truncated => thread,
        Ok(_) => return stop("the comment list is incomplete").await,
        Err(_) => return stop("the comments cannot be read").await,
    };
    let from_verdicts = rejections_in(&thread.comments, agent);
    let handoff = newest_handoff(&thread.comments, &issue.key);
    let judged = handoff
        .as_ref()
        .and_then(|h| Some((h.head.as_deref()?, h.pr?)));
    let mut report = None;
    let mut accepted: Option<String> = None;
    let decision = match judged {
        None => Decision::Rejected(no_handoff()),
        Some((head, pr)) => {
            let case = Case {
                key: &issue.key,
                repo: &project.repo,
                base: &project.base,
                pr,
                head,
            };
            match poll(ports, config, &case, &issue.id, &mut accepted).await {
                Ok(Decision::Rejected(rejection)) => {
                    Decision::Rejected(with_excerpts(ports, project.repo.as_str(), rejection).await)
                }
                Ok(Decision::Approved { ignored, jobs }) => {
                    let missing = Err(MappingError::Missing);
                    let mapping = handoff.as_ref().map_or(&missing, |h| &h.criteria);
                    let mapping = mapping.as_deref();
                    let (decision, judged_report) =
                        check_criteria(ports, &project.repo, mapping, ignored, &jobs).await;
                    report = judged_report;
                    decision
                }
                Ok(decision) => decision,
                Err(reason) => return fail(ports, config, &issue.id, &issue.key, &reason).await,
            }
        }
    };
    let facts = Judged {
        issue,
        handoff: handoff.as_ref(),
        commit: judged.map(|(head, pr)| (accepted.as_deref().unwrap_or(head), pr)),
        handed_off: accepted
            .is_some()
            .then(|| judged.map(|(head, _)| head))
            .flatten(),
        from_verdicts,
        report: report.as_ref(),
    };
    finish(ports, config, &facts, &decision).await
}

/// Reads GitHub until the gate can decide.
async fn poll(
    ports: &CiGatePorts<'_>,
    config: &CiGateConfig,
    case: &Case<'_>,
    issue: &RemoteId,
    accepted: &mut Option<String>,
) -> Result<Decision, String> {
    let limits = &config.limits;
    let mut required: Option<Vec<RequiredCheck>> = None;
    let mut compared: Option<(String, bool)> = None;
    loop {
        match read(ports, case, &mut required, &mut compared).await {
            Ok(None) => return Ok(Decision::Rejected(missing_pull(case.pr))),
            Ok(Some((pull, runs, head))) => {
                *accepted = (head != case.head).then(|| head.clone());
                let case = &Case {
                    head: &head,
                    ..*case
                };
                let required = required.as_deref().unwrap_or_default();
                if required.is_empty() {
                    return Err(format!("no required checks configured on {}", case.base));
                }
                // Read on every poll: an infrastructure sub-issue can be merged during the wait.
                let Ok(children) = ports.issues.children(issue).await else {
                    return Err("the sub-issues cannot be read".to_owned());
                };
                let seen = Observation {
                    case,
                    pull: &pull,
                    required,
                    runs: &runs,
                    children: &children,
                };
                match decide(&seen, ports.clock.elapsed(), limits) {
                    Decision::Wait => {}
                    decision => return Ok(decision),
                }
            }
            Err(ForgeError) => {
                (ports.log)("GitHub could not be read; trying again");
                if ports.clock.elapsed() >= limits.max_wait {
                    return Err("GitHub could not be read within the wait".to_owned());
                }
            }
        }
        ports.clock.sleep(limits.poll).await;
    }
}

async fn read(
    ports: &CiGatePorts<'_>,
    case: &Case<'_>,
    required: &mut Option<Vec<RequiredCheck>>,
    compared: &mut Option<(String, bool)>,
) -> Result<Option<(Pull, Vec<CheckRun>, String)>, ForgeError> {
    let Some(pull) = ports.forge.pull(case.repo, case.pr).await? else {
        return Ok(None);
    };
    if required.is_none() {
        *required = Some(ports.forge.required_checks(case.repo, case.base).await?);
    }
    // The judged head: the handed-off one, or the pull request's when only reviews changed
    // since (D84). The comparison is kept for the pair until the head moves.
    let head = if pull.head_sha != case.head && stands_for(ports, case, &pull, compared).await? {
        pull.head_sha.clone()
    } else {
        case.head.to_owned()
    };
    let runs = ports.forge.check_runs(case.repo, &head).await?;
    Ok(Some((pull, runs, head)))
}

/// Whether the pull request's later head stands for the handed-off one (D84), comparing each
/// pair once.
async fn stands_for(
    ports: &CiGatePorts<'_>,
    case: &Case<'_>,
    pull: &Pull,
    compared: &mut Option<(String, bool)>,
) -> Result<bool, ForgeError> {
    if let Some((sha, same)) = compared.as_ref()
        && *sha == pull.head_sha
    {
        return Ok(*same);
    }
    let comparison = ports
        .forge
        .compare(case.repo, case.head, &pull.head_sha)
        .await?;
    let same = comparison.is_some_and(|c| reviews_only(&c));
    *compared = Some((pull.head_sha.clone(), same));
    Ok(same)
}

/// Most failing checks that get an excerpt in one verdict.
const MAX_EXCERPTS: usize = 5;

/// Adds the excerpt of the first 5 failing checks, in name order. A read that fails only leaves
/// that part out: the finding itself is already decided.
async fn with_excerpts(ports: &CiGatePorts<'_>, repo: &str, mut rejection: Rejection) -> Rejection {
    let mut failing: Vec<usize> = (0..rejection.findings.len())
        .filter(|i| rejection.findings[*i].failed.is_some())
        .collect();
    failing.sort_by_key(|i| {
        rejection.findings[*i]
            .failed
            .as_ref()
            .map(|f| f.name.clone())
    });
    for index in failing.into_iter().take(MAX_EXCERPTS) {
        let Some(failed) = rejection.findings[index].failed.clone() else {
            continue;
        };
        let annotations = ports
            .forge
            .annotations(repo, failed.check_run)
            .await
            .unwrap_or_default();
        let log = match failed.job {
            Some(job) => ports.forge.job_log(repo, job).await,
            None => Ok(None),
        };
        let shown = match (&log, failed.job) {
            (Ok(Some(text)), _) => JobLog::Text(text),
            (Ok(None), Some(_)) => JobLog::Gone,
            _ => JobLog::Skipped,
        };
        rejection.findings[index].excerpt = excerpt(&annotations, shown);
    }
    rejection
}

/// The criteria mapping (D77), judged once every required check is green: each listed test needs a
/// `PASS` line in the log of a required GitHub Actions check. A log that cannot be read proves
/// nothing. The logs come from the pull request's own code, so this catches mistakes, not forgery.
async fn check_criteria(
    ports: &CiGatePorts<'_>,
    repo: &str,
    mapping: Result<&[Criterion], &MappingError>,
    ignored: Vec<String>,
    jobs: &[Option<u64>],
) -> (Decision, Option<CriteriaReport>) {
    let mapping = match mapping {
        Ok(mapping) => mapping,
        Err(error) => return (Decision::Rejected(no_mapping(error, ignored)), None),
    };
    let mut texts: Vec<Option<String>> = Vec::new();
    // Only a mapping with a test needs the logs.
    let needs_logs = mapping
        .iter()
        .any(|c| matches!(c.covers, Covers::Test { .. }));
    for job in jobs.iter().filter(|_| needs_logs) {
        let text = match job {
            Some(job) => ports.forge.job_log(repo, *job).await.ok().flatten(),
            None => None,
        };
        texts.push(text);
    }
    let logs: Vec<LogRead<'_>> = texts
        .iter()
        .map(|t| t.as_deref().map_or(LogRead::Unreadable, LogRead::Text))
        .collect();
    let report = check_mapping(mapping, &logs);
    let decision = if report.findings.is_empty() {
        Decision::Approved {
            ignored,
            jobs: Vec::new(),
        }
    } else {
        Decision::Rejected(rejection_of(&report.findings, ignored))
    };
    (decision, Some(report))
}

fn missing_pull(number: u64) -> Rejection {
    let mut rejection = no_handoff();
    rejection.findings[0].issue = format!("pull request #{number} does not exist");
    "open the pull request and hand off again".clone_into(&mut rejection.findings[0].fix);
    rejection
}

struct Judged<'a> {
    issue: &'a GateIssue,
    handoff: Option<&'a Handoff>,
    /// The judged commit and pull request, when the handoff had both.
    commit: Option<(&'a str, u64)>,
    /// The handed-off commit, when `commit` is a later one accepted by the reviews-only rule.
    handed_off: Option<&'a str>,
    from_verdicts: u32,
    /// The criteria mapping judged against the logs, when it was.
    report: Option<&'a CriteriaReport>,
}

/// Writes the result. Before any write the issue is read again: if it left `integration`,
/// someone else moved it and nothing is written.
async fn finish(
    ports: &CiGatePorts<'_>,
    config: &CiGateConfig,
    facts: &Judged<'_>,
    decision: &Decision,
) -> GateOutcome {
    let issue = facts.issue;
    let fresh = match ports.issues.issue(&issue.id).await {
        Ok(fresh) if fresh.status == "integration" => fresh,
        Ok(_) => return GateOutcome::Moved,
        Err(_) => return write_failed(ports, "the issue cannot be read"),
    };
    let from_test_suite = facts.handoff.is_some_and(Handoff::from_test_suite);
    let none = Rejection::default();
    let (head, pr) = facts.commit.unzip();
    let build = |outcome: Outcome<'_>, rejection: &Rejection, ignored: &[String]| {
        verdict_comment(&VerdictFacts {
            key: &issue.key,
            head,
            pr,
            handoff_at: facts.handoff.map(|h| h.at),
            outcome,
            rejection,
            ignored,
            from_test_suite,
            criteria: facts.report,
            accepted_from: facts.handed_off,
        })
    };
    match decision {
        Decision::Wait => write_failed(ports, "the gate ended without a decision"),
        Decision::Approved { ignored, .. } => {
            let text = build(Outcome::Approved, &none, ignored);
            if let Err(e) = ports.issues.post_comment(&issue.id, &text).await {
                return write_failed(ports, &e.to_string());
            }
            if twice(|| ports.issues.set_status(&issue.id, APPROVED_STATUS))
                .await
                .is_err()
            {
                return write_failed(ports, "the status could not be changed");
            }
            GateOutcome::Approved
        }
        Decision::Rejected(rejection) => {
            let rejections = next_count(facts.from_verdicts, &fresh.rejects);
            let blocked = rejections >= REJECT_LIMIT;
            let back = if from_test_suite {
                "test_suite"
            } else {
                "in_dev"
            };
            let counter = rejections.to_string();
            let key = "fogon_rejects_integration";
            if twice(|| ports.issues.set_metadata(&issue.id, key, &counter))
                .await
                .is_err()
            {
                return write_failed(ports, "the counter could not be saved");
            }
            let outcome = Outcome::Rejected {
                rejections,
                back,
                blocked,
            };
            let text = build(outcome, rejection, &[]);
            if let Err(e) = ports.issues.post_comment(&issue.id, &text).await {
                return write_failed(ports, &e.to_string());
            }
            let moved = if blocked {
                hand_to_chief(ports, config, &issue.id, "in_dev").await
            } else {
                twice(|| ports.issues.set_status(&issue.id, back)).await
            };
            if moved.is_err() {
                return write_failed(ports, "the status could not be changed");
            }
            GateOutcome::Rejected {
                rejections,
                blocked,
            }
        }
    }
}

/// Saves where the issue goes back to, blocks it and assigns it to the Chief of Staff.
async fn hand_to_chief(
    ports: &CiGatePorts<'_>,
    config: &CiGateConfig,
    issue: &RemoteId,
    resume: &str,
) -> Result<(), OrchestratorError> {
    twice(|| {
        ports
            .issues
            .set_metadata(issue, "fogon_resume_status", resume)
    })
    .await?;
    twice(|| ports.issues.set_status(issue, "blocked")).await?;
    twice(|| ports.issues.assign_agent(issue, &config.chief_of_staff)).await
}

/// The gate could not decide: a note, then the issue goes to the Chief of Staff. The counter is
/// untouched and nothing is approved.
async fn fail(
    ports: &CiGatePorts<'_>,
    config: &CiGateConfig,
    issue: &RemoteId,
    key: &str,
    reason: &str,
) -> GateOutcome {
    (ports.log)(&format!("gate error: {reason}"));
    let note = error_note(key, reason);
    let done = async {
        ports.issues.post_comment(issue, &note).await?;
        hand_to_chief(ports, config, issue, "integration").await
    }
    .await;
    if done.is_err() {
        (ports.log)("the gate error could not be written to Multica");
    }
    GateOutcome::GateError(reason.to_owned())
}

fn write_failed(ports: &CiGatePorts<'_>, reason: &str) -> GateOutcome {
    (ports.log)(&format!("write failed: {reason}"));
    GateOutcome::WriteFailed(reason.to_owned())
}

/// A write that is safe to repeat, tried once more when it fails.
async fn twice<F, Fut>(write: F) -> Result<(), OrchestratorError>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<(), OrchestratorError>>,
{
    match write().await {
        Ok(()) => Ok(()),
        Err(_) => write().await,
    }
}
