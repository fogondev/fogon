use std::collections::HashMap;

use super::collect::MetricsError;
use super::ports::MetricsStore;
use crate::factory::application::StateStore;
use crate::factory::domain::{AgentState, ProjectState, RemoteId, StateScope, Timestamp};
use crate::metrics::domain::{
    ActivityCursor, ActivityQuery, ActivityStatus, IssueKey, IssueRef, RunView, activity_status,
    duration_seconds, run_view,
};
use crate::shared::domain::Name;

/// What [`activity_page`] reads besides the ports.
pub struct ActivityContext<'a> {
    /// Projects and agents of the factory.
    pub state: &'a dyn StateStore,
    /// Where the collected runs are kept.
    pub store: &'a dyn MetricsStore,
    /// The factory's scope.
    pub scope: &'a StateScope,
    /// The current time (for the duration of runs in flight).
    pub now: Timestamp,
}

/// The filters and the page of a request, already validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityFilter {
    /// Only runs of the factory agent with this name.
    pub agent: Option<Name>,
    /// Only runs of this project's issues.
    pub project: Option<Name>,
    /// Only runs of this issue.
    pub issue: Option<IssueKey>,
    /// Only runs with this status.
    pub status: Option<ActivityStatus>,
    /// Only runs created at or after this.
    pub since: Option<Timestamp>,
    /// Only runs created before this.
    pub until: Option<Timestamp>,
    /// Where the page starts.
    pub after: Option<ActivityCursor>,
    /// The most runs in the page (1 to 200).
    pub limit: usize,
}

/// A run of the activity (the contract's `ActivityRun`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityRun {
    /// Its issue.
    pub issue: IssueRef,
    /// The run itself.
    pub run: RunView,
    /// `<project> on <issue key>`.
    pub description: String,
    /// What the screen shows.
    pub status: ActivityStatus,
    /// Whole seconds it took (or has taken so far).
    pub duration_seconds: Option<u64>,
}

/// One page of runs and where the next one starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityPage {
    /// The runs, newest first.
    pub runs: Vec<ActivityRun>,
    /// Set when there are more runs after this page.
    pub next_cursor: Option<ActivityCursor>,
}

/// The projects of the factory the request is about: the one named, or all of them.
fn wanted_projects<'a>(projects: &'a [ProjectState], name: Option<&Name>) -> Vec<&'a ProjectState> {
    projects
        .iter()
        .filter(|p| name.is_none_or(|name| p.name == *name))
        .collect()
}

/// One page of the activity: the stored runs of the factory's projects that match `filter`.
/// An agent name that is not one of the factory's gives an empty page.
///
/// # Errors
/// A state error when the state cannot be read.
pub async fn activity_page(
    ctx: &ActivityContext<'_>,
    filter: &ActivityFilter,
) -> Result<ActivityPage, MetricsError> {
    let projects = ctx.state.projects(ctx.scope).await?;
    let agents = ctx.state.agents(ctx.scope).await?;
    activity_over(&projects, &agents, ctx, filter).await
}

/// [`activity_page`] over projects and agents the caller already has.
///
/// # Errors
/// As [`activity_page`].
pub async fn activity_over(
    projects: &[ProjectState],
    agents: &[AgentState],
    ctx: &ActivityContext<'_>,
    filter: &ActivityFilter,
) -> Result<ActivityPage, MetricsError> {
    let empty = ActivityPage {
        runs: Vec::new(),
        next_cursor: None,
    };
    // A project that is not one of the factory's has no runs.
    let projects = wanted_projects(projects, filter.project.as_ref());
    if filter.project.is_some() && projects.is_empty() {
        return Ok(empty);
    }
    let wanted: Option<Vec<RemoteId>> = match &filter.agent {
        None => None,
        Some(name) => {
            let found: Vec<RemoteId> = agents
                .iter()
                .filter(|agent| agent.name == *name)
                .map(|agent| agent.remote_id.clone())
                .collect();
            if found.is_empty() {
                return Ok(empty);
            }
            Some(found)
        }
    };
    let query = ActivityQuery {
        agents: wanted,
        issue: filter.issue.clone(),
        status: filter.status,
        since: filter.since,
        until: filter.until,
        projects: projects.iter().map(|p| p.remote_id.clone()).collect(),
        after: filter.after.clone(),
        limit: filter.limit,
    };
    let mut records = ctx.store.activity(ctx.scope, &query).await?;
    let more = records.len() > filter.limit;
    records.truncate(filter.limit);
    let next_cursor = more
        .then(|| {
            records
                .last()
                .map(|r| ActivityCursor::new(r.run.created_at.0, r.row_id.clone()))
        })
        .flatten();
    let by_id: HashMap<&RemoteId, &str> = projects
        .iter()
        .map(|project| (&project.remote_id, project.name.as_str()))
        .collect();
    let agent_names: HashMap<&RemoteId, &str> = agents
        .iter()
        .map(|agent| (&agent.remote_id, agent.name.as_str()))
        .collect();
    let runs = records
        .iter()
        .filter_map(|record| {
            let project = by_id.get(&record.issue.project)?;
            let key = record.issue.key.to_string();
            Some(ActivityRun {
                description: format!("{project} on {key}"),
                status: activity_status(
                    &record.run,
                    record.issue.status.as_str(),
                    record.latest_of_issue,
                ),
                duration_seconds: duration_seconds(&record.run, ctx.now),
                run: run_view(&record.run, &agent_names),
                issue: IssueRef {
                    key,
                    title: record.issue.title.as_ref().map(ToString::to_string),
                    project: (*project).to_owned(),
                    status: record.issue.status.to_string(),
                },
            })
        })
        .collect();
    Ok(ActivityPage { runs, next_cursor })
}
