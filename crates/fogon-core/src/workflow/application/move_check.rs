//! The move check of routing (spec FOGO-172, "The move check"): every `status_changed` activity
//! of an issue after the routing watermark is checked once and gets one row. Read-only: the check
//! reads through [`MoveSource`], which has no write operation, and records rows in `fogond`'s own
//! state. It never writes to the orchestrator.

use std::collections::HashSet;

use async_trait::async_trait;

use super::MoveSource;
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::workflow::domain::transitions::{WorkflowPolicy, check_activity};

/// Issues whose timeline one cycle reads, at most (N1).
pub const READS_PER_CYCLE: usize = 40;

/// Where routing starts: nothing at or before the watermark is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoutingStart {
    /// Written once, the first time routing runs in a state database.
    pub watermark: Timestamp,
    /// The newest `completed_at` queued so far; starts at the watermark.
    pub cursor: Timestamp,
}

/// An issue waiting for its timeline to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedIssue {
    /// The orchestrator's id.
    pub id: RemoteId,
    /// The key, for the one line a failed read leaves.
    pub key: String,
    /// Consecutive failed reads (FOGO-177 escalates at 5).
    pub failures: u32,
}

/// The verdict on one activity, as the state keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveRow {
    /// The activity's id: unique per scope.
    pub activity: String,
    /// The issue.
    pub issue: RemoteId,
    /// Who moved it, when the server said.
    pub actor: Option<String>,
    /// When it moved.
    pub at: Timestamp,
    /// `allowed`, `illegal_move`, `member` or `system`.
    pub outcome: &'static str,
    /// The refused rule of an `illegal_move`.
    pub rule: Option<String>,
}

/// Port to the state of the routing (`fogon-sqlite`).
#[async_trait]
pub trait RoutingStore: Send + Sync {
    /// The watermark and the queue cursor; the first call in a state database writes `now` as both.
    ///
    /// # Errors
    /// When the store cannot be read or written.
    async fn begin(&self, scope: &StateScope, now: Timestamp) -> Result<RoutingStart, StateError>;

    /// Queues the issues that are not queued yet and moves the cursor to `cursor` when it is
    /// newer. A queued issue keeps its place and its failures.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn enqueue(
        &self,
        scope: &StateScope,
        issues: &[(RemoteId, String)],
        cursor: Timestamp,
        now: Timestamp,
    ) -> Result<(), StateError>;

    /// The `limit` oldest queued issues, oldest first.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn queued(
        &self,
        scope: &StateScope,
        limit: usize,
    ) -> Result<Vec<QueuedIssue>, StateError>;

    /// Records the rows (an activity that has one keeps it) and takes the issue off the queue, in
    /// one transaction.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn finish(
        &self,
        scope: &StateScope,
        issue: &RemoteId,
        rows: &[MoveRow],
    ) -> Result<(), StateError>;

    /// A failed read: the issue goes to the back of the queue and its failures grow by one.
    /// Returns the failures now.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn fail(
        &self,
        scope: &StateScope,
        issue: &RemoteId,
        now: Timestamp,
    ) -> Result<u32, StateError>;

    /// Which of these escalation subjects (`run:<id>`, `move:<activity>`, `unreadable:<issue>`)
    /// were already handed to the Chief of Staff (FOGO-177).
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn escalated(
        &self,
        scope: &StateScope,
        subjects: &[String],
    ) -> Result<HashSet<String>, StateError>;

    /// Marks a subject as escalated; marking twice changes nothing.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn escalate(
        &self,
        scope: &StateScope,
        subject: &str,
        now: Timestamp,
    ) -> Result<(), StateError>;

    /// Sets the outcome of a row read again (an "unknown actor" row that is the pull request
    /// merge becomes `system`) and clears its rule.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn reclassify(
        &self,
        scope: &StateScope,
        activity: &str,
        outcome: &str,
    ) -> Result<(), StateError>;

    /// A failed hand-over of a subject: its failures grow by one and it goes behind the subjects
    /// that failed less. Returns the failures now.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn fail_subject(
        &self,
        scope: &StateScope,
        subject: &str,
        now: Timestamp,
    ) -> Result<u32, StateError>;

    /// The `limit` `illegal_move` rows whose `move:<activity>` subject is not escalated, the ones
    /// that failed least first, then the oldest.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn unescalated_moves(
        &self,
        scope: &StateScope,
        limit: usize,
    ) -> Result<Vec<MoveRow>, StateError>;
}

/// What one cycle gives the check.
pub struct MoveCheckCycle<'a> {
    /// The factory's scope.
    pub scope: &'a StateScope,
    /// The tables of the factory's projects.
    pub policy: &'a WorkflowPolicy,
    /// The cycle's time.
    pub now: Timestamp,
    /// Issues with a run seen finished: id, key, `completed_at` of the run.
    pub finished: &'a [(RemoteId, String, Timestamp)],
    /// Issues whose status differs from the previous cycle's.
    pub changed: &'a [(RemoteId, String)],
}

/// Reads and checks the queued issues of one cycle. Returns one line per failed read, each naming
/// the issue key and nothing else.
///
/// # Errors
/// [`StateError`] when the routing state cannot be read or written.
pub async fn check_moves(
    source: &dyn MoveSource,
    store: &dyn RoutingStore,
    cycle: &MoveCheckCycle<'_>,
) -> Result<Vec<String>, StateError> {
    let start = store.begin(cycle.scope, cycle.now).await?;
    let mut cursor = start.cursor;
    let mut found: Vec<(RemoteId, String)> = Vec::new();
    for (id, key, completed) in cycle
        .finished
        .iter()
        .filter(|(_, _, at)| *at >= start.cursor)
    {
        cursor = cursor.max(*completed);
        found.push((id.clone(), key.clone()));
    }
    found.extend(cycle.changed.iter().cloned());
    store
        .enqueue(cycle.scope, &found, cursor, cycle.now)
        .await?;
    let mut lines = Vec::new();
    for queued in store.queued(cycle.scope, READS_PER_CYCLE).await? {
        if let Some(rows) = rows_of(source, cycle.policy, &queued, start.watermark).await {
            store.finish(cycle.scope, &queued.id, &rows).await?;
        } else {
            store.fail(cycle.scope, &queued.id, cycle.now).await?;
            lines.push(format!(
                "{}: move check could not read the issue",
                queued.key
            ));
        }
    }
    Ok(lines)
}

/// The rows of the activities after the watermark; `None` when a read failed or came cut.
async fn rows_of(
    source: &dyn MoveSource,
    policy: &WorkflowPolicy,
    queued: &QueuedIssue,
    watermark: Timestamp,
) -> Option<Vec<MoveRow>> {
    let issue = source.move_issue(queued.id.as_str()).await.ok()?;
    let Some(table) = issue
        .project_id
        .as_deref()
        .and_then(|project| policy.table(project))
    else {
        return Some(Vec::new());
    };
    let thread = source.move_thread(&queued.id).await.ok()?;
    let history = source.move_history(&queued.id).await.ok()?;
    let mut rows = Vec::new();
    for (index, activity) in history.activities.iter().enumerate() {
        if activity.at <= watermark {
            continue;
        }
        let verdict = check_activity(&table, &issue, &history, &thread, index).ok()?;
        rows.push(MoveRow {
            activity: activity.id.clone(),
            issue: queued.id.clone(),
            actor: activity
                .actor
                .as_ref()
                .map(|who| who.id.as_str().to_owned()),
            at: activity.at,
            outcome: verdict.outcome(),
            rule: verdict.rule().map(str::to_owned),
        });
    }
    Some(rows)
}
