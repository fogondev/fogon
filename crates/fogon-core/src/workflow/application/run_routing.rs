//! The run routing (spec FOGO-172, "When routing looks at a run", "Never during an active run",
//! "Writes and idempotence"): records every ended run once and applies what its agent posted but
//! did not apply. Reads go through [`MoveSource`], run reads through [`RunSource`], and the only
//! writes are those of [`RoutingWrites`], which take what a [`Plan`] holds after the allow-list.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;

use super::{MoveRow, MoveSource, QueuedIssue, RoutingStore};
use crate::factory::application::{OrchestratorError, StateError};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::workflow::domain::AuthorKind;
use crate::workflow::domain::routing::{
    FORBIDDEN_STATUSES, Holder, Plan, Routed, RunFacts, Seen, blocked_without_chief, classify,
    note_allowed, note_header_for, note_text_for, refused, route, safe, wake_chief,
    wake_chief_closed,
};
use crate::workflow::domain::transitions::{
    CHIEF_OF_STAFF, Facts, MoveIssue, MoveVerdict, Table, WorkflowPolicy, check_activity,
};

/// Runs recorded at most per cycle.
pub const RECORDED_PER_CYCLE: usize = 20;
/// Runs looked at at most per cycle.
pub const LOOKED_AT_PER_CYCLE: usize = 60;
/// Queued issues read at once: the queue holds the issues of a few cycles.
const QUEUE_READ: usize = 10_000;
/// Rows or issues handed over at most per cycle.
const ESCALATED_PER_CYCLE: usize = 10;
/// Failed timeline reads in a row after which the Chief of Staff is told.
const UNREADABLE_AFTER: u32 = 5;
/// The most a `fogon_rejects_<gate>` counter may hold.
pub const MAX_COUNTER: u32 = 1000;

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
    /// The outcome of each of these runs that already has a row.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn routed(
        &self,
        scope: &StateScope,
        runs: &[String],
    ) -> Result<HashMap<String, String>, StateError>;

    /// Replaces the outcome of a run that has a row (FOGO-177 decides `judgment` and
    /// `illegal_move` rows again).
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn rewrite(
        &self,
        scope: &StateScope,
        run_issue: (&RemoteId, &RemoteId),
        outcome: &str,
        now: Timestamp,
    ) -> Result<(), StateError>;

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
        .is_none_or(|status| table.has(status) && !FORBIDDEN_STATUSES.contains(&status));
    let metadata_ok = plan.metadata().is_none_or(|(key, value)| {
        key.strip_prefix("fogon_rejects_")
            .is_some_and(|gate| table.is_gate(gate))
            && value.parse::<u32>().is_ok_and(|n| n <= MAX_COUNTER)
            && value.bytes().all(|b| b.is_ascii_digit())
    });
    let resume_ok = plan
        .resume()
        .is_none_or(|status| table.has(status) && !FORBIDDEN_STATUSES.contains(&status));
    let assign_ok = !plan.assigns_chief() || table.agent(CHIEF_OF_STAFF).is_some();
    status_ok && metadata_ok && resume_ok && assign_ok
}

/// The outcomes FOGO-177 decides again, once, with the issue's state as it is now.
const RECONSIDERED: [&str; 2] = ["judgment", "illegal_move"];

/// Looks at the ended runs of one cycle, oldest first, and records and applies what it can; then
/// hands to the Chief of Staff the moves and the unreadable issues nobody was told about.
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
    let again = reconsidered(ports, cycle, &done).await?;
    let mut open: Vec<&Candidate> = cycle
        .candidates
        .iter()
        .filter(|c| {
            c.completed > start.watermark
                && (!done.contains_key(c.run.as_str()) || again.contains(c.run.as_str()))
        })
        .collect();
    open.sort_by_key(|c| (cycle.deferred.contains(c.run.as_str()), c.completed));
    let queue = ports.queue.queued(cycle.scope, QUEUE_READ).await?;
    let queued: HashSet<RemoteId> = queue.iter().map(|q| q.id.clone()).collect();
    let mut report = RunReport::default();
    for candidate in open.iter().take(LOOKED_AT_PER_CYCLE) {
        if report.recorded >= RECORDED_PER_CYCLE {
            break;
        }
        let later = open
            .iter()
            .any(|o| o.issue == candidate.issue && o.completed > candidate.completed);
        let again = again.contains(candidate.run.as_str());
        let outcome = if queued.contains(&candidate.issue) {
            None
        } else {
            decide(ports, cycle, (candidate, later, again), &mut report.lines).await?
        };
        if let Some(outcome) = outcome {
            let run_issue = (&candidate.run, &candidate.issue);
            if again {
                ports
                    .rows
                    .rewrite(cycle.scope, run_issue, outcome, cycle.now)
                    .await?;
                let subject = subject_of("run", candidate.run.as_str());
                ports
                    .queue
                    .escalate(cycle.scope, &subject, cycle.now)
                    .await?;
            } else {
                ports
                    .rows
                    .record(cycle.scope, run_issue, outcome, cycle.now)
                    .await?;
            }
            report.recorded += 1;
        } else {
            report.skipped.insert(candidate.run.as_str().to_owned());
        }
    }
    escalate(ports, cycle, &queue, &mut report.lines).await?;
    Ok(report)
}

/// The runs recorded `judgment` or `illegal_move` that were not decided again yet.
async fn reconsidered(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    done: &HashMap<String, String>,
) -> Result<HashSet<String>, StateError> {
    let subjects: Vec<String> = done
        .iter()
        .filter(|(_, outcome)| RECONSIDERED.contains(&outcome.as_str()))
        .map(|(run, _)| subject_of("run", run))
        .collect();
    let marked = ports.queue.escalated(cycle.scope, &subjects).await?;
    Ok(subjects
        .iter()
        .filter(|subject| !marked.contains(*subject))
        .filter_map(|subject| subject.strip_prefix("run:").map(str::to_owned))
        .collect())
}

/// The key a handed-over subject is remembered by: `run:<id>`, `move:<activity>` or
/// `unreadable:<issue>`.
fn subject_of(label: &str, id: &str) -> String {
    format!("{label}:{id}")
}

/// What a handover did.
enum Handover {
    /// The Chief of Staff was woken.
    Woke,
    /// Nothing to write: the issue moved on, or the Chief of Staff already has it.
    Nothing,
    /// An active run, or the issue changed during the write: decide again next cycle.
    Wait,
    /// A read or a write failed.
    Failed,
}

/// Hands one `illegal_move` row to the Chief of Staff: the note names the rule, the issue stays
/// where it is (never set back) and goes to `blocked` with `fogon_resume_status` = its status.
async fn hand_over_move(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    table: &Table,
    issue: &MoveIssue,
    row: &MoveRow,
) -> Result<Handover, StateError> {
    let subject = subject_of("move", &row.activity);
    let marked = ports
        .queue
        .escalated(cycle.scope, std::slice::from_ref(&subject))
        .await?;
    if !marked.is_empty() {
        return Ok(Handover::Nothing);
    }
    let Ok(history) = ports.source.move_history(&issue.id).await else {
        return Ok(Handover::Failed);
    };
    let Some(index) = history.activities.iter().position(|a| a.id == row.activity) else {
        return Ok(Handover::Failed);
    };
    let activity = &history.activities[index];
    if row.rule.as_deref() == Some("unknown actor") {
        // A row recorded before the merge exception: read again, it may be the merge ("System moves").
        let Ok(thread) = ports.source.move_thread(&issue.id).await else {
            return Ok(Handover::Failed);
        };
        match check_activity(table, issue, &history, &thread, index) {
            Ok(MoveVerdict::System) => {
                ports
                    .queue
                    .reclassify(cycle.scope, &row.activity, "system")
                    .await?;
                return Ok(Handover::Nothing);
            }
            Ok(_) => {}
            Err(_) => return Ok(Handover::Failed),
        }
    }
    let by = row
        .actor
        .as_deref()
        .and_then(|actor| table.role_of(actor))
        .unwrap_or("unknown");
    let sentence = refused(&activity.from, &activity.to, by, row.rule.as_deref());
    let plan = (issue.status == activity.to)
        .then(|| {
            let holder = Holder::of(issue);
            wake_chief(table, &issue.status, holder, &sentence)
                .or_else(|| wake_chief_closed(table, &issue.status, holder, &sentence))
        })
        .flatten();
    let handed = match plan {
        None => Handover::Nothing,
        Some(plan) => match write(
            ports,
            cycle,
            table,
            (&issue.id, "move", &row.activity),
            &plan,
        )
        .await
        {
            Ok(true) => Handover::Woke,
            Ok(false) => return Ok(Handover::Wait),
            Err(()) => return Ok(Handover::Failed),
        },
    };
    ports
        .queue
        .escalate(cycle.scope, &subject, cycle.now)
        .await?;
    Ok(handed)
}

/// Failed hand-overs of one subject after which it is given up, with one line.
const GIVE_UP_AFTER: u32 = 5;

/// Counts a failed hand-over of `subject`: it goes behind the others, and after
/// [`GIVE_UP_AFTER`] failures it is marked and one line says it could not be handed over.
async fn failed(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    (subject, what): (&str, &str),
    lines: &mut Vec<String>,
) -> Result<(), StateError> {
    let failures = ports
        .queue
        .fail_subject(cycle.scope, subject, cycle.now)
        .await?;
    if failures >= GIVE_UP_AFTER {
        ports
            .queue
            .escalate(cycle.scope, subject, cycle.now)
            .await?;
        lines.push(format!(
            "{what} could not be handed over to the Chief of Staff"
        ));
    }
    Ok(())
}

/// Hands over what no run covers: every `illegal_move` row of the move check, and the issues whose
/// timeline could not be read 5 cycles in a row. Each is handed over once; a subject that keeps
/// failing goes to the back and is given up after a few cycles.
async fn escalate(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    queue: &[QueuedIssue],
    lines: &mut Vec<String>,
) -> Result<(), StateError> {
    for row in ports
        .queue
        .unescalated_moves(cycle.scope, ESCALATED_PER_CYCLE)
        .await?
    {
        let subject = subject_of("move", &row.activity);
        let what = format!("move {}", row.activity);
        let Some((issue, table)) = readable(ports, cycle, &row.issue).await else {
            failed(ports, cycle, (&subject, &what), lines).await?;
            continue;
        };
        let Some(table) = table else {
            // No table, no way to hand it over: it is never looked at again.
            ports
                .queue
                .escalate(cycle.scope, &subject, cycle.now)
                .await?;
            continue;
        };
        if matches!(
            hand_over_move(ports, cycle, &table, &issue, &row).await?,
            Handover::Failed
        ) {
            failed(ports, cycle, (&subject, &what), lines).await?;
        }
    }
    let stuck: Vec<(&QueuedIssue, String)> = queue
        .iter()
        .filter(|q| q.failures >= UNREADABLE_AFTER)
        .map(|q| (q, subject_of("unreadable", q.id.as_str())))
        .collect();
    let subjects: Vec<String> = stuck.iter().map(|(_, s)| s.clone()).collect();
    let marked = ports.queue.escalated(cycle.scope, &subjects).await?;
    let pending = stuck
        .into_iter()
        .filter(|(_, subject)| !marked.contains(subject))
        .take(ESCALATED_PER_CYCLE);
    for (queued, subject) in pending {
        if hand_over_unreadable(ports, cycle, queued).await? {
            ports
                .queue
                .escalate(cycle.scope, &subject, cycle.now)
                .await?;
        } else {
            let what = format!("issue {}", queued.key);
            failed(ports, cycle, (&subject, &what), lines).await?;
        }
    }
    Ok(())
}

/// Tells the Chief of Staff that the move check cannot read `queued`. `false`: a read or a write
/// failed, or the issue was busy; try again next cycle.
async fn hand_over_unreadable(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    queued: &QueuedIssue,
) -> Result<bool, StateError> {
    let Some((issue, Some(table))) = readable(ports, cycle, &queued.id).await else {
        return Ok(false);
    };
    let sentence = format!("move check cannot read {}", safe(&queued.key));
    let Some(plan) = wake_chief(&table, &issue.status, Holder::of(&issue), &sentence) else {
        return Ok(true);
    };
    let subject = (&queued.id, "issue", queued.id.as_str());
    Ok(write(ports, cycle, &table, subject, &plan)
        .await
        .unwrap_or(false))
}

/// The issue, and the table of its project when the policy has one; `None` when it cannot be read.
async fn readable(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    id: &RemoteId,
) -> Option<(MoveIssue, Option<Table>)> {
    let issue = ports.source.move_issue(id.as_str()).await.ok()?;
    let table = issue
        .project_id
        .as_deref()
        .and_then(|project| cycle.policy.table(project));
    Some((issue, table))
}

/// The outcome to record, or `None` when the run is looked at again next cycle. `again` is a row
/// FOGO-177 decides a second time.
async fn decide(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    (candidate, later, again): (&Candidate, bool, bool),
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
    let facts_of_run = run_facts(run, candidate);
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
    let illegal: Vec<&MoveRow> = rows
        .iter()
        .filter(|r| r.outcome == "illegal_move")
        .collect();
    if let Some(outcome) = classify(&table, &facts_of_run, !illegal.is_empty(), later) {
        if outcome != "illegal_move" {
            return Ok(Some(outcome));
        }
        let step = illegal_run(ports, cycle, (&table, &issue), &illegal).await?;
        return Ok(match step {
            Handover::Woke => Some("woke_chief_of_staff"),
            Handover::Nothing => Some("illegal_move"),
            Handover::Wait => None,
            Handover::Failed => return fail("write to the issue"),
        });
    }
    if runs.iter().any(|r| !r.is_terminal()) {
        return Ok(None);
    }
    let Some(routed) = decision(ports, &table, &issue, (&facts_of_run, &rows), again).await else {
        return fail("read the issue");
    };
    let Some(plan) = routed.plan else {
        return Ok(Some(routed.outcome));
    };
    match write(
        ports,
        cycle,
        &table,
        (&candidate.issue, "run", candidate.run.as_str()),
        &plan,
    )
    .await
    {
        Ok(true) => Ok(Some(routed.outcome)),
        Ok(false) => Ok(None),
        Err(()) => fail("write to the issue"),
    }
}

fn run_facts(run: &RunRecord, candidate: &Candidate) -> RunFacts {
    RunFacts {
        agent: run.agent.as_ref().map(|a| a.as_str().to_owned()),
        status: run.status.clone(),
        started: run.started,
        completed: run.completed.unwrap_or(candidate.completed),
    }
}

/// A run whose agent moved the issue illegally: the newest of its refused moves that the issue
/// still stands on is handed over; the others of the run are marked once a note was posted or
/// nothing is left to hand over, so that they do not make a second note.
async fn illegal_run(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    (table, issue): (&Table, &MoveIssue),
    illegal: &[&MoveRow],
) -> Result<Handover, StateError> {
    let mut step = Handover::Nothing;
    for row in illegal.iter().rev() {
        step = hand_over_move(ports, cycle, table, issue, row).await?;
        if !matches!(step, Handover::Nothing) {
            break;
        }
    }
    if matches!(step, Handover::Woke | Handover::Nothing) {
        for row in illegal {
            let subject = subject_of("move", &row.activity);
            ports
                .queue
                .escalate(cycle.scope, &subject, cycle.now)
                .await?;
        }
    }
    Ok(step)
}

/// The write path: the active-run check again, then, before each write, the re-read of the
/// issue. The order is note, counter, resume status, status, assignment. `Ok(false)`: stopped with
/// nothing more to write, the run is decided again next cycle. `Err`: a write or a read failed.
/// `subject` is the issue, and the label and id the note names (`run`, `move` or `issue`).
async fn write(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    table: &Table,
    (issue, label, id): (&RemoteId, &str, &str),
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
        post_note(ports, cycle, issue, (label, id), sentence).await?;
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

/// Posts the routing note named by `(label, id)`, unless the human's account already did (N3):
/// only a comment by `human` as a member with the note's exact header counts, so an agent's
/// look-alike neither suppresses nor replaces the real one.
async fn post_note(
    ports: &RunPorts<'_>,
    cycle: &RunCycle<'_>,
    issue: &RemoteId,
    (label, id): (&str, &str),
    sentence: &str,
) -> Result<(), ()> {
    let human = cycle.human.ok_or(())?;
    let text = note_text_for(label, id, sentence);
    if !note_allowed(&text) {
        return Err(());
    }
    let thread = ports.source.move_thread(issue).await.map_err(drop)?;
    if thread.truncated {
        return Err(());
    }
    let header = note_header_for(label, id);
    let posted = thread.comments.iter().any(|c| {
        c.author.kind == AuthorKind::Member && c.author.id == *human && c.body.starts_with(&header)
    });
    if posted {
        return Ok(());
    }
    ports.writes.route_note(issue, &text).await.map_err(drop)
}

/// Reads the thread and the history, builds the facts and decides; `None` when a read failed or
/// the history is incomplete. A row decided again (`again`) whose issue moved after the run is
/// `superseded`.
async fn decision(
    ports: &RunPorts<'_>,
    table: &Table,
    issue: &MoveIssue,
    (run, rows): (&RunFacts, &[MoveRow]),
    again: bool,
) -> Option<Routed> {
    let thread = ports.source.move_thread(&issue.id).await.ok()?;
    let history = ports.source.move_history(&issue.id).await.ok()?;
    let facts = Facts::build(issue, &history, &thread, table).ok()?;
    if again && history.activities.iter().any(|a| a.at > run.completed) {
        // Moved on since: nothing to decide, except an issue left `blocked` without the Chief of
        // Staff.
        return Some(
            blocked_without_chief(table, &facts, Holder::of(issue))
                .unwrap_or_else(Routed::superseded),
        );
    }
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
        holder: Holder::of(issue),
    };
    Some(route(table, role, run, &seen))
}
