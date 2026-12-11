use std::collections::HashMap;

use super::ports::{Collected, MetricsStore, UsageSource};
use crate::factory::application::{Clock, OrchestratorError, StateError, StateStore};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::metrics::domain::{
    IssueBatch, IssueCursor, IssueKey, RemoteIssue, RemoteRun, StoreOutcome, StoredRun, Timeline,
    TokenCounts, UsageTotal,
};
use crate::shared::domain::Name;

/// Everything `collect_usage` needs.
pub struct CollectContext<'a> {
    /// Projects and agents of the factory (read only).
    pub state: &'a dyn StateStore,
    /// Where runs come from.
    pub source: &'a dyn UsageSource,
    /// Where they are kept.
    pub store: &'a dyn MetricsStore,
    /// The factory's scope.
    pub scope: &'a StateScope,
    /// The time of the collection.
    pub clock: &'a dyn Clock,
}

/// What a collection did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectSummary {
    /// Projects read.
    pub projects: u64,
    /// Issues the orchestrator listed.
    pub issues_seen: u64,
    /// Issues whose runs were fetched.
    pub issues_fetched: u64,
    /// Runs stored for the first time.
    pub runs_added: u64,
    /// Stored runs that changed.
    pub runs_updated: u64,
    /// Status changes stored for the first time.
    pub changes_added: u64,
    /// One line per record or issue that was skipped.
    pub warnings: Vec<String>,
}

impl CollectSummary {
    /// Counts what storing one issue changed.
    fn add(&mut self, outcome: &StoreOutcome) {
        self.changes_added += outcome.changes_added;
        self.runs_added += outcome.runs_added;
        self.runs_updated += outcome.runs_updated;
    }
}

/// Why a collection or a report failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetricsError {
    /// The state has no project.
    #[error("no projects in the state; run `fogon sync --apply` or `fogon adopt` first")]
    NoProjects,
    /// The orchestrator failed; what was stored before stays stored.
    #[error("{0}")]
    Orchestrator(#[from] OrchestratorError),
    /// The state failed.
    #[error("{0}")]
    State(#[from] StateError),
    /// The board was asked for a project the factory does not have.
    #[error("no such project")]
    UnknownProject,
    /// A token sum does not fit in 64 bits.
    #[error("token totals overflow")]
    Overflow,
}

/// What the orchestrator says about one issue.
struct IssueRead {
    runs: Collected<RemoteRun>,
    timeline: Timeline,
}

/// The runs and the status changes of one issue.
async fn read_issue(
    source: &dyn UsageSource,
    issue: &RemoteId,
) -> Result<IssueRead, OrchestratorError> {
    Ok(IssueRead {
        runs: source.runs(issue).await?,
        timeline: source.status_changes(issue).await?,
    })
}

/// The runs of an issue, each with the project it belongs to.
fn with_project(key: &IssueKey, runs: Vec<RemoteRun>, project: &Name) -> Vec<StoredRun> {
    runs.into_iter()
        .map(|run| StoredRun {
            issue_key: key.clone(),
            project: Some(project.clone()),
            run,
        })
        .collect()
}

/// Whether nothing needs the issue to be fetched again: its markers are the same, no run is in
/// flight, and everything the collector keeps about it is stored.
fn is_unchanged(cursor: &IssueCursor, issue: &RemoteIssue) -> bool {
    cursor.updated_at == issue.updated_at
        && cursor.last_activity_at == issue.last_activity_at
        && !cursor.has_in_flight_run
        && (cursor.has_title || issue.title.is_none())
}

/// Reads the runs and status changes of every issue of the factory's projects into the metrics
/// store.
///
/// An issue's runs and timeline are fetched when it is new, when its markers changed, when a
/// stored run is still in flight, or when `full` is set. The issue list is always read.
///
/// # Errors
/// [`MetricsError::NoProjects`] before any request; the first orchestrator or state error
/// otherwise (rows stored before it stay). A 404 on one issue only skips that issue.
pub async fn collect_usage(
    ctx: &CollectContext<'_>,
    full: bool,
) -> Result<CollectSummary, MetricsError> {
    let projects = ctx.state.projects(ctx.scope).await?;
    if projects.is_empty() {
        return Err(MetricsError::NoProjects);
    }
    let cursors: HashMap<RemoteId, _> = ctx
        .store
        .issue_cursors(ctx.scope)
        .await?
        .into_iter()
        .map(|cursor| (cursor.issue.clone(), cursor))
        .collect();

    let mut summary = CollectSummary {
        projects: projects.len() as u64,
        ..CollectSummary::default()
    };
    for project in &projects {
        let listed = ctx.source.issues(&project.remote_id).await?;
        summary.warnings.extend(listed.skipped);
        for issue in listed.items {
            summary.issues_seen += 1;
            let unchanged = cursors
                .get(&issue.id)
                .is_some_and(|cursor| is_unchanged(cursor, &issue));
            if unchanged && !full {
                continue;
            }
            let read = match read_issue(ctx.source, &issue.id).await {
                Ok(read) => read,
                Err(OrchestratorError::NotFound) => {
                    summary.warnings.push(format!(
                        "issue {}: no longer in the orchestrator, skipped",
                        issue.id
                    ));
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            summary.issues_fetched += 1;
            let IssueRead {
                runs: fetched,
                timeline,
            } = read;
            summary.warnings.extend(fetched.skipped);
            summary.warnings.extend(timeline.skipped);
            let runs = with_project(&issue.key, fetched.items, &project.name);
            let batch = IssueBatch {
                project: project.remote_id.clone(),
                issue,
                runs,
                changes: timeline.changes,
                timeline_truncated: timeline.truncated,
                collected_at: ctx.clock.now(),
            };
            let outcome = ctx.store.store_issue(ctx.scope, batch).await?;
            summary.add(&outcome);
        }
    }
    Ok(summary)
}

/// The grand total of the runs that started (else were created) in `[since, until)`.
///
/// # Errors
/// [`MetricsError::Overflow`] when a counter does not fit in 64 bits; a state error otherwise.
pub async fn usage_total(
    store: &dyn MetricsStore,
    scope: &StateScope,
    since: Timestamp,
    until: Timestamp,
) -> Result<UsageTotal, MetricsError> {
    let runs = store.runs_between(scope, since, until).await?;
    let mut total = UsageTotal::default();
    for stored in &runs {
        total.runs += 1;
        for line in &stored.run.usage {
            total.tokens = total
                .tokens
                .checked_add(line.tokens)
                .ok_or(MetricsError::Overflow)?;
        }
    }
    // The sum of the four counters must fit too, so the printed total never wraps.
    TokenCounts::total(total.tokens).ok_or(MetricsError::Overflow)?;
    Ok(total)
}
