use std::collections::{HashMap, HashSet};

use super::ports::{Collected, MetricsStore, RecipeSource, UsageSource};
use crate::factory::application::{Clock, OrchestratorError, StateError, StateStore};
use crate::factory::domain::{AgentState, RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    Conversation, IssueBatch, IssueCursor, IssueKey, RemoteComment, RemoteIssue, RemoteRun,
    RunMessages, StoreOutcome, StoredComment, StoredRun, Timeline, TokenCounts, UsageTotal,
};

/// Everything `collect_usage` needs.
pub struct CollectContext<'a> {
    /// Projects and agents of the factory (read only).
    pub state: &'a dyn StateStore,
    /// Where runs come from.
    pub source: &'a dyn UsageSource,
    /// Where the recipes of the runs are written.
    pub recipes: &'a dyn RecipeSource,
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
    /// Comments stored for the first time.
    pub comments_added: u64,
    /// Runs whose messages were read (counts and guard refusals) for the first time.
    pub messages_read: u64,
    /// Runs whose recipe was read and stored for the first time.
    pub recipes_joined: u64,
    /// One line per record or issue that was skipped.
    pub warnings: Vec<String>,
}

impl CollectSummary {
    /// Counts what storing one issue changed.
    fn add(&mut self, outcome: &StoreOutcome) {
        self.changes_added += outcome.changes_added;
        self.runs_added += outcome.runs_added;
        self.runs_updated += outcome.runs_updated;
        self.comments_added += outcome.comments_added;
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
    /// An issue sheet was asked for an issue the state does not have.
    #[error("no issue {0} in the state; run `fogon stats` to collect it")]
    UnknownIssue(String),
    /// A token sum does not fit in 64 bits.
    #[error("token totals overflow")]
    Overflow,
}

/// What the orchestrator says about one issue.
struct IssueRead {
    runs: Collected<RemoteRun>,
    timeline: Timeline,
    comments: Collected<RemoteComment>,
}

/// The runs, the status changes and the comments of one issue.
async fn read_issue(
    source: &dyn UsageSource,
    issue: &RemoteId,
) -> Result<IssueRead, OrchestratorError> {
    Ok(IssueRead {
        runs: source.runs(issue).await?,
        timeline: source.status_changes(issue).await?,
        comments: source.comments(issue).await?,
    })
}

/// The messages of the runs of an issue that are over and were not read before: counts and guard
/// refusals only. A run whose messages the orchestrator does not have is kept as unreadable, so
/// it is not asked for again.
async fn read_run_messages(
    ctx: &CollectContext<'_>,
    issue: &RemoteId,
    runs: &[RemoteRun],
) -> Result<Vec<RunMessages>, MetricsError> {
    let known = ctx.store.message_runs(ctx.scope, issue).await?;
    let mut read = Vec::new();
    for run in runs
        .iter()
        .filter(|run| !run.status.in_flight() && !known.contains(&run.id))
    {
        read.push(ctx.source.run_message_stats(&run.id).await?);
    }
    Ok(read)
}

/// The runs and comments of an issue with the role of their agents, when the state knows it.
fn with_roles(
    key: &IssueKey,
    runs: Vec<RemoteRun>,
    comments: Vec<RemoteComment>,
    roles: &HashMap<&RemoteId, Role>,
) -> (Vec<StoredRun>, Vec<StoredComment>) {
    let runs = runs
        .into_iter()
        .map(|run| StoredRun {
            issue_key: key.clone(),
            role: run.agent.as_ref().and_then(|a| roles.get(a).copied()),
            run,
        })
        .collect();
    let comments = comments
        .into_iter()
        .map(|comment| StoredComment {
            issue_key: key.clone(),
            role: comment
                .author
                .id
                .as_ref()
                .and_then(|id| roles.get(id).copied()),
            comment,
        })
        .collect();
    (runs, comments)
}

/// Whether nothing needs the issue to be fetched again: its markers are the same, no run is in
/// flight, and everything the collector keeps about it is stored.
fn is_unchanged(cursor: &IssueCursor, issue: &RemoteIssue) -> bool {
    cursor.updated_at == issue.updated_at
        && cursor.last_activity_at == issue.last_activity_at
        && !cursor.has_in_flight_run
        && (cursor.has_title || issue.title.is_none())
        && cursor.has_conversation
        && !cursor.has_uncollected_messages
}

/// Gives each agent's role to its stored runs that have none.
async fn assign_roles(ctx: &CollectContext<'_>, agents: &[AgentState]) -> Result<(), MetricsError> {
    for agent in agents {
        // A project's agent has no role (D105): its runs stay unmapped until E4 reworks metrics.
        if let Some(role) = agent.role {
            ctx.store
                .assign_role(ctx.scope, &agent.remote_id, role)
                .await?;
        }
    }
    Ok(())
}

/// Reads the runs and status changes of every issue of the factory's projects into the metrics
/// store.
///
/// An issue's runs and timeline are fetched when it is new, when its markers changed, when a stored run is
/// still in flight, or when `full` is set. The issue list is always read.
///
/// # Errors
/// [`MetricsError::NoProjects`] before any request; the first orchestrator or state error
/// otherwise (rows stored before it stay). A 404 on one issue only skips that issue.
#[allow(clippy::too_many_lines)] // one pass over the workspace; splitting it hides the shape
pub async fn collect_usage(
    ctx: &CollectContext<'_>,
    full: bool,
) -> Result<CollectSummary, MetricsError> {
    let projects = ctx.state.projects(ctx.scope).await?;
    if projects.is_empty() {
        return Err(MetricsError::NoProjects);
    }
    let agents = ctx.state.agents(ctx.scope).await?;
    assign_roles(ctx, &agents).await?;
    let roles: HashMap<&RemoteId, _> = agents
        .iter()
        .filter_map(|a| Some((&a.remote_id, a.role?)))
        .collect();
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
    // The runs stored for the first time in this collection: their recipe is looked up at any age.
    let mut stored_now: Vec<RemoteId> = Vec::new();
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
                comments,
            } = read;
            summary.warnings.extend(fetched.skipped);
            summary.warnings.extend(timeline.skipped);
            summary.warnings.extend(comments.skipped);
            let run_messages = read_run_messages(ctx, &issue.id, &fetched.items).await?;
            summary.messages_read += run_messages.len() as u64;
            let run_ids: Vec<RemoteId> = fetched.items.iter().map(|r| r.id.clone()).collect();
            let (runs, comments) = with_roles(&issue.key, fetched.items, comments.items, &roles);
            let batch = IssueBatch {
                project: project.remote_id.clone(),
                issue,
                runs,
                changes: timeline.changes,
                timeline_truncated: timeline.truncated,
                conversation: Conversation {
                    actors: timeline.actors,
                    comments,
                },
                run_messages,
                collected_at: ctx.clock.now(),
            };
            let outcome = ctx.store.store_issue(ctx.scope, batch).await?;
            summary.add(&outcome);
            if outcome.runs_added > 0 {
                stored_now.extend(run_ids);
            }
        }
    }
    summary.recipes_joined = join_recipes(ctx, stored_now).await?;
    Ok(summary)
}

/// How far back a run without a recipe is looked up again: older runs stay unknown.
const RECIPE_WINDOW_MILLIS: i64 = 30 * 24 * 3_600_000;

/// Reads the recipe of the runs stored in this collection and of every stored run of the last 30
/// days that has none (its file did not exist yet), and stores the ones found. A stored recipe
/// is never replaced, so a run that has one is ignored.
async fn join_recipes(
    ctx: &CollectContext<'_>,
    stored_now: Vec<RemoteId>,
) -> Result<u64, MetricsError> {
    let since = Timestamp(ctx.clock.now().0.saturating_sub(RECIPE_WINDOW_MILLIS));
    let mut wanted = ctx.store.runs_without_recipe(ctx.scope, since).await?;
    let mut seen: HashSet<RemoteId> = wanted.iter().cloned().collect();
    wanted.extend(
        stored_now
            .into_iter()
            .filter(|run| seen.insert(run.clone())),
    );
    let found: Vec<_> = wanted
        .into_iter()
        .filter_map(|run| ctx.recipes.recipe(&run).map(|recipe| (run, recipe)))
        .collect();
    Ok(ctx.store.store_recipes(ctx.scope, &found).await?)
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
