//! The run routing (spec FOGO-172, "When routing looks at a run", "Never during an active run",
//! "Writes and idempotence"): records every ended run once and applies what its agent posted but
//! did not apply. Reads go through [`MoveSource`], run reads through [`RunSource`], and the only
//! writes are those of [`RoutingWrites`], which take what a [`Plan`] holds after the allow-list.

use std::collections::HashSet;

use async_trait::async_trait;

use super::{MoveRow, MoveSource, RoutingStore};
use crate::factory::application::{OrchestratorError, StateError};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::workflow::domain::AuthorKind;
use crate::workflow::domain::routing::{
    Plan, Routed, RunFacts, Seen, classify, note_allowed, note_header, note_text, route,
};
use crate::workflow::domain::transitions::{
    CHIEF_OF_STAFF, Facts, MoveIssue, Table, WorkflowPolicy,
};

/// Runs recorded at most per cycle.
pub const RECORDED_PER_CYCLE: usize = 20;
/// Runs looked at at most per cycle.
pub const LOOKED_AT_PER_CYCLE: usize = 60;
/// Queued issues read at once: the queue holds the issues of a few cycles.
const QUEUE_READ: usize = 10_000;
/// The most a `fogon_rejects_<gate>` counter may hold.
pub const MAX_COUNTER: u32 = 1000;
/// Statuses routing never moves an issue to (N2).
const FORBIDDEN: [&str; 4] = ["done", "cancelled", "backlog", "todo"];

/// One run of an issue, as `listIssueRuns` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    /// The run's id.
    pub id: RemoteId,
    /// Its agent, when known.
    pub agent: Option<RemoteId>,
    /// Its status.
    pub status: String,
    /// `started_at`, or `created_at` when it never started.
    pub started: Timestamp,
    /// `completed_at`.
    pub completed: Option<Timestamp>,
}

impl RunRecord {
    /// Whether the run reached `completed`, `failed` or `cancelled`.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self.status.as_str(), "completed" | "failed" | "cancelled")
    }
}

/// Port: the runs of an issue (`listIssueRuns`). Read only.
#[async_trait]
pub trait RunSource: Send + Sync {
    /// Every run of the issue.
    async fn issue_runs(&self, issue: &RemoteId) -> Result<Vec<RunRecord>, OrchestratorError>;
}

/// Port: the writes of the routing, with the human's token. Callers go through
/// [`route_runs`], which checks the allow-list first; the adapter checks it again.
#[async_trait]
pub trait RoutingWrites: Send + Sync {
    /// Moves the issue to a status.
    async fn route_status(&self, issue: &RemoteId, status: &str) -> Result<(), OrchestratorError>;
    /// Sets `fogon_rejects_<gate>` or `fogon_resume_status`.
    async fn route_metadata(
        &self,
        issue: &RemoteId,
        key: &str,
        value: &str,
    ) -> Result<(), OrchestratorError>;
    /// Posts a routing note (the full text, header included). The adapter refuses any other text.
    async fn route_note(&self, issue: &RemoteId, text: &str) -> Result<(), OrchestratorError>;
    /// Assigns the issue to the Chief of Staff's agent.
    async fn route_assign(
        &self,
        issue: &RemoteId,
        agent: &RemoteId,
    ) -> Result<(), OrchestratorError>;
}

/// Port: the run rows of the routing state (`fogon-sqlite`).
#[async_trait]
pub trait RunStore: Send + Sync {
    /// Which of these runs already have a row.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn routed(
        &self,
        scope: &StateScope,
        runs: &[String],
    ) -> Result<HashSet<String>, StateError>;

    /// The move rows of `issue` by `actor` at a time in `[from, to]`.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn moves_between(
        &self,
        scope: &StateScope,
        issue: &RemoteId,
        actor: &str,
        window: (Timestamp, Timestamp),
    ) -> Result<Vec<MoveRow>, StateError>;

    /// Records the run, given as `(run, issue)` (a run that has a row keeps it).
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn record(
        &self,
        scope: &StateScope,
        run_issue: (&RemoteId, &RemoteId),
        outcome: &str,
        now: Timestamp,
    ) -> Result<(), StateError>;
}

/// A run that ended, as the cycle's snapshot saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The run.
    pub run: RemoteId,
    /// Its issue.
    pub issue: RemoteId,
    /// The issue's key.
    pub key: String,
    /// `completed_at`.
    pub completed: Timestamp,
}

/// What one cycle gives the run routing.
pub struct RunCycle<'a> {
    /// The factory's scope.
    pub scope: &'a StateScope,
    /// The tables of the factory's projects.
    pub policy: &'a WorkflowPolicy,
    /// The cycle's time.
    pub now: Timestamp,
    /// The runs the snapshot saw ended.
    pub candidates: &'a [Candidate],
    /// Runs skipped last cycle: they go after the rest.
    pub deferred: &'a HashSet<String>,
    /// The human's member id (`getCurrentUser`), read once at start: the author of every routing
    /// note. `None` when it could not be read: a run that needs a note waits.
    pub human: Option<&'a RemoteId>,
}

/// What a cycle did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RunReport {
    /// One line per failed read or write, naming the issue key and nothing else.
    pub lines: Vec<String>,
    /// The runs looked at and not recorded.
    pub skipped: HashSet<String>,
    /// How many runs were recorded.
    pub recorded: usize,
}

/// What the cycle talks to.
pub struct RunPorts<'a> {
    /// Reads of the issue.
    pub source: &'a dyn MoveSource,
    /// Reads of the runs.
    pub runs: &'a dyn RunSource,
    /// Writes to the orchestrator.
    pub writes: &'a dyn RoutingWrites,
    /// The routing state.
    pub queue: &'a dyn RoutingStore,
    /// The run rows.
    pub rows: &'a dyn RunStore,
}

/// Whether the plan only holds what the allow-list lets through (N2): a status of the table other
/// than `done`, `cancelled`, `backlog` and `todo`; a `fogon_rejects_<gate>` of a gate of the table
/// with a decimal value up to 1000; a resume status of the table; an assignment only when the
/// table has a Chief of Staff agent.
#[must_use]
pub fn plan_allowed(table: &Table, plan: &Plan) -> bool {
    let status_ok = plan
        .status()
        .is_none_or(|status| table.has(status) && !FORBIDDEN.contains(&status));
    let metadata_ok = plan.metadata().is_none_or(|(key, value)| {
        key.strip_prefix("fogon_rejects_")
            .is_some_and(|gate| table.is_gate(gate))
            && value.parse::<u32>().is_ok_and(|n| n <= MAX_COUNTER)
            && value.bytes().all(|b| b.is_ascii_digit())
    });
    let resume_ok = plan
        .resume()
        .is_none_or(|status| table.has(status) && !FORBIDDEN.contains(&status));
    let assign_ok = !plan.assigns_chief() || table.agent(CHIEF_OF_STAFF).is_some();
    status_ok && metadata_ok && resume_ok && assign_ok
}

/// Looks at the ended runs of one cycle, oldest first, and records and applies what it can.
///
/// # Errors
/// [`StateError`] when the routing state cannot be read or written.
pub async fn route_runs(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
) -> Result<RunReport, StateError> {
    let start = ports.queue.begin(cycle.scope, cycle.now).await?;
    let ids: Vec<String> = cycle
        .candidates
        .iter()
        .map(|c| c.run.as_str().to_owned())
        .collect();
    let done = ports.rows.routed(cycle.scope, &ids).await?;
    let mut open: Vec<&Candidate> = cycle
        .candidates
        .iter()
        .filter(|c| c.completed > start.watermark && !done.contains(c.run.as_str()))
        .collect();
    open.sort_by_key(|c| (cycle.deferred.contains(c.run.as_str()), c.completed));
    let queued: HashSet<RemoteId> = ports
        .queue
        .queued(cycle.scope, QUEUE_READ)
        .await?
        .into_iter()
        .map(|q| q.id)
        .collect();
    let mut report = RunReport::default();
    for candidate in open.iter().take(LOOKED_AT_PER_CYCLE) {
        if report.recorded >= RECORDED_PER_CYCLE {
            break;
        }
        let later = open
            .iter()
            .any(|o| o.issue == candidate.issue && o.completed > candidate.completed);
        let outcome = if queued.contains(&candidate.issue) {
            None
        } else {
            decide(ports, cycle, candidate, later, &mut report.lines).await?
        };
        if let Some(outcome) = outcome {
            ports
                .rows
                .record(
                    cycle.scope,
                    (&candidate.run, &candidate.issue),
                    outcome,
                    cycle.now,
                )
                .await?;
            report.recorded += 1;
        } else {
            report.skipped.insert(candidate.run.as_str().to_owned());
        }
    }
    Ok(report)
}

/// The outcome to record, or `None` when the run is looked at again next cycle.
async fn decide(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    candidate: &Candidate,
    later: bool,
    lines: &mut Vec<String>,
) -> Result<Option<&'static str>, StateError> {
    let mut fail = |what: &str| {
        lines.push(format!("{}: run routing could not {what}", candidate.key));
        Ok(None)
    };
    let runs = match ports.runs.issue_runs(&candidate.issue).await {
        Ok(runs) => runs,
        Err(OrchestratorError::NotFound) => return Ok(Some("superseded")),
        Err(_) => return fail("read the runs"),
    };
    let Some(run) = runs
        .iter()
        .find(|r| r.id == candidate.run && r.is_terminal())
    else {
        return Ok(None);
    };
    let Ok(issue) = ports.source.move_issue(candidate.issue.as_str()).await else {
        return fail("read the issue");
    };
    let Some(table) = issue
        .project_id
        .as_deref()
        .and_then(|project| cycle.policy.table(project))
    else {
        return Ok(None);
    };
    let facts_of_run = RunFacts {
        agent: run.agent.as_ref().map(|a| a.as_str().to_owned()),
        status: run.status.clone(),
        started: run.started,
        completed: run.completed.unwrap_or(candidate.completed),
    };
    let window = (facts_of_run.started, facts_of_run.completed);
    let rows = match &facts_of_run.agent {
        Some(agent) => {
            ports
                .rows
                .moves_between(cycle.scope, &candidate.issue, agent, window)
                .await?
        }
        None => Vec::new(),
    };
    let illegal = rows.iter().any(|row| row.outcome == "illegal_move");
    if let Some(outcome) = classify(&table, &facts_of_run, illegal, later) {
        return Ok(Some(outcome));
    }
    if runs.iter().any(|r| !r.is_terminal()) {
        return Ok(None);
    }
    let Some(routed) = decision(ports, &table, &issue, &facts_of_run, &rows).await else {
        return fail("read the issue");
    };
    let Some(plan) = routed.plan else {
        return Ok(Some(routed.outcome));
    };
    match write(
        ports,
        cycle,
        &table,
        (&candidate.issue, &candidate.run),
        &plan,
    )
    .await
    {
        Ok(true) => Ok(Some(routed.outcome)),
        Ok(false) => Ok(None),
        Err(()) => fail("write to the issue"),
    }
}

/// The write path: the active-run check again, then, before each write, the re-read of the
/// issue. The order is note, counter, resume status, status, assignment. `Ok(false)`: stopped with
/// nothing more to write, the run is decided again next cycle. `Err`: a write or a read failed.
async fn write(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    table: &Table,
    (issue, run): (&RemoteId, &RemoteId),
    plan: &Plan,
) -> Result<bool, ()> {
    if !plan_allowed(table, plan) {
        return Err(());
    }
    let runs = ports.runs.issue_runs(issue).await.map_err(drop)?;
    if runs.iter().any(|r| !r.is_terminal()) {
        return Ok(false);
    }
    let still_in = |status: &str| {
        let status = status.to_owned();
        async move {
            let now = ports
                .source
                .move_issue(issue.as_str())
                .await
                .map_err(drop)?;
            Ok::<_, ()>(now.status == status)
        }
    };
    if let Some(sentence) = plan.note() {
        if !still_in(plan.expected_status()).await? {
            return Ok(false);
        }
        post_note(ports, cycle, (issue, run), sentence).await?;
    }
    let metadata = plan
        .metadata()
        .into_iter()
        .chain(plan.resume().map(|status| ("fogon_resume_status", status)));
    for (key, value) in metadata {
        if !still_in(plan.expected_status()).await? {
            return Ok(false);
        }
        ports
            .writes
            .route_metadata(issue, key, value)
            .await
            .map_err(drop)?;
    }
    if let Some(status) = plan.status() {
        if !still_in(plan.expected_status()).await? {
            return Ok(false);
        }
        ports
            .writes
            .route_status(issue, status)
            .await
            .map_err(drop)?;
    }
    if plan.assigns_chief() {
        let chief = table
            .agent(CHIEF_OF_STAFF)
            .and_then(|id| RemoteId::new(id).ok())
            .ok_or(())?;
        if !still_in(plan.status().unwrap_or_else(|| plan.expected_status())).await? {
            return Ok(false);
        }
        ports
            .writes
            .route_assign(issue, &chief)
            .await
            .map_err(drop)?;
    }
    Ok(true)
}

/// Posts the routing note of the run that just ended, unless the human's account already did
/// (N3): only a comment by `human` as a member with the note's exact header counts, so an agent's
/// look-alike neither suppresses nor replaces the real one.
async fn post_note(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    (issue, run): (&RemoteId, &RemoteId),
    sentence: &str,
) -> Result<(), ()> {
    let human = cycle.human.ok_or(())?;
    let text = note_text(run.as_str(), sentence);
    if !note_allowed(&text) {
        return Err(());
    }
    let thread = ports.source.move_thread(issue).await.map_err(drop)?;
    if thread.truncated {
        return Err(());
    }
    let header = note_header(run.as_str());
    let posted = thread.comments.iter().any(|c| {
        c.author.kind == AuthorKind::Member && c.author.id == *human && c.body.starts_with(&header)
    });
    if posted {
        return Ok(());
    }
    ports.writes.route_note(issue, &text).await.map_err(drop)
}

/// Reads the thread and the history, builds the facts and decides; `None` when a read failed or
/// the history is incomplete.
async fn decision(
    ports: &RunPorts<'_>,
    table: &Table,
    issue: &MoveIssue,
    run: &RunFacts,
    rows: &[MoveRow],
) -> Option<Routed> {
    let thread = ports.source.move_thread(&issue.id).await.ok()?;
    let history = ports.source.move_history(&issue.id).await.ok()?;
    let facts = Facts::build(issue, &history, &thread, table).ok()?;
    let moved: Vec<_> = history
        .activities
        .iter()
        .filter(|a| rows.iter().any(|row| row.activity == a.id))
        .cloned()
        .collect();
    let role = run
        .agent
        .as_deref()
        .and_then(|agent| table.role_of(agent))
        .unwrap_or_default();
    let seen = Seen {
        moved: &moved,
        facts: &facts,
        history: &history,
    };
    Some(route(table, role, run, &seen))
}
