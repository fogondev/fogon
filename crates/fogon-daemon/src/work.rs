//! The orchestrator's work as the app's board: tickets and runs read through the control port,
//! and the read models of the service board, the activity and the stats built over them. The
//! metrics domain of `fogon-core` keeps its vocabulary (D105: one agent station per project; the
//! `ready_for_human` status of the app is the ticket's `in_review`), and this module is the one
//! place that translates.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use fogon_core::chat::control::ControlApi;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::{
    AgentState, Factory, FogonId, ProjectState, RemoteId, StateScope, Timestamp,
};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{
    ActivityIssue, ActivityQuery, ActivityRecord, BoardIssue, BoardRun, IssueKey, IssueTimeline,
    IssueTitle, ModelId, ProviderName, RemoteRun, RunStatus as MetricRun, RunTokens, StatusChange,
    StatusKey, StoredRun, TokenCounts, UsageLine, activity_status,
};
use fogon_core::shared::domain::Name;
use fogon_core::work::application::{TicketFilter, WorkError};
use fogon_core::work::domain::{
    AgentProfile, KeyPrefix, Project, Run, RunStatus, Ticket, TicketStatus,
};

/// The most tickets one read holds.
const TICKETS: u32 = 300;
/// The newest tickets whose runs are read (the rest only show their status).
const TICKETS_WITH_RUNS: usize = 120;
/// The scope the read models are asked with: there is one workspace, the orchestrator's.
pub(crate) const SCOPE: &str = "fogon";

/// A ticket status as the app names it (`in_review` is `ready_for_human` there).
pub(crate) fn board_status(status: TicketStatus) -> &'static str {
    match status {
        TicketStatus::InReview => "ready_for_human",
        other => other.as_str(),
    }
}

/// A run status as the metrics domain names it.
fn run_state(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Queued => "queued",
        RunStatus::Claimed => "dispatched",
        RunStatus::Running => "running",
        RunStatus::Succeeded => "completed",
        RunStatus::Failed | RunStatus::Lost => "failed",
        RunStatus::Cancelled => "cancelled",
    }
}

/// The id every agent station of a project goes by.
fn agent_id(project: &str) -> String {
    format!("agent:{project}")
}

/// What the factory says about the stations: projects and agents in the shape the board reads,
/// and the model each project's agent runs (the orchestrator's runs carry tokens, not models).
#[derive(Debug, Clone, Default)]
pub(crate) struct Roster {
    pub(crate) projects: Vec<ProjectState>,
    pub(crate) agents: Vec<AgentState>,
    models: HashMap<String, (String, String)>,
}

impl Roster {
    pub(crate) fn of(factory: &Factory) -> Self {
        let placeholder = FogonId::parse("00000000-0000-0000-0000-000000000000");
        let Ok(zero) = placeholder else {
            return Self::default();
        };
        let mut roster = Self::default();
        for project in factory.projects() {
            let name = project.name.as_str();
            let home = project
                .repos
                .iter()
                .find(|repo| repo.home)
                .or_else(|| project.repos.first())
                .map_or_default(|repo| repo.url.clone());
            let Ok(remote) = RemoteId::new(name) else {
                continue;
            };
            let Ok(agent_remote) = RemoteId::new(agent_id(name)) else {
                continue;
            };
            roster.projects.push(ProjectState {
                id: zero.clone(),
                name: project.name.clone(),
                home_repo: home,
                remote_id: remote,
            });
            let profile = factory
                .agent_profiles()
                .iter()
                .find(|profile| profile.name == project.agent_profile);
            if let Some(profile) = profile {
                roster.agents.push(AgentState {
                    id: zero.clone(),
                    name: project.name.clone(),
                    project: Some(project.name.clone()),
                    provider: profile.provider,
                    runtime: zero.clone(),
                    remote_id: agent_remote,
                });
                roster.models.insert(
                    name.to_owned(),
                    (
                        profile.provider.id().to_owned(),
                        profile
                            .model
                            .clone()
                            .unwrap_or_else(|| "default".to_owned()),
                    ),
                );
            }
        }
        roster
    }

    /// The projects as the orchestrator keeps them: a name, a key prefix and the agent's provider.
    /// Prefixes are made from the name; a taken one gets a digit.
    pub(crate) fn orchestrator_projects(factory: &Factory) -> Vec<Project> {
        let mut taken: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for project in factory.projects() {
            let Ok(base) = KeyPrefix::from_name(project.name.as_str()) else {
                continue;
            };
            let mut prefix = base.as_str().to_owned();
            let mut n = 2;
            while taken.contains(&prefix) {
                prefix = format!("{}{n}", &base.as_str()[..base.as_str().len().min(5)]);
                n += 1;
            }
            let Ok(key_prefix) = KeyPrefix::new(&prefix) else {
                continue;
            };
            taken.push(prefix);
            let provider = factory
                .agent_profiles()
                .iter()
                .find(|profile| profile.name == project.agent_profile)
                .map_or("claude-code", |profile| profile.provider.id());
            out.push(Project::new(
                project.name.as_str(),
                key_prefix,
                AgentProfile::new(provider),
            ));
        }
        out
    }

    fn model_of(&self, project: &str) -> (String, String) {
        self.models
            .get(project)
            .cloned()
            .unwrap_or_else(|| ("claude-code".to_owned(), "default".to_owned()))
    }
}

/// The work as of one read.
#[derive(Debug, Default)]
pub(crate) struct WorkView {
    pub(crate) tickets: Vec<Ticket>,
    runs: HashMap<String, Vec<Run>>,
}

impl WorkView {
    /// Reads the newest tickets and the runs of the newest ones.
    ///
    /// # Errors
    /// What the control port answers when it cannot be read.
    pub(crate) async fn read(control: &dyn ControlApi) -> Result<Self, WorkError> {
        let tickets = control.tickets(&TicketFilter::default(), TICKETS).await?;
        let mut runs = HashMap::new();
        for ticket in tickets.iter().take(TICKETS_WITH_RUNS) {
            if ticket.status == TicketStatus::Backlog {
                continue;
            }
            runs.insert(ticket.id.to_string(), control.runs(&ticket.key).await?);
        }
        Ok(Self { tickets, runs })
    }

    pub(crate) fn runs_of(&self, ticket: &Ticket) -> &[Run] {
        self.runs.get(ticket.id.as_str()).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn ticket(&self, key: &str) -> Option<&Ticket> {
        self.tickets
            .iter()
            .find(|ticket| ticket.key.to_string() == key)
    }
}

fn millis(at: i64) -> Timestamp {
    Timestamp(at)
}

fn board_run(run: &Run, project: &str) -> Option<BoardRun> {
    Some(BoardRun {
        id: RemoteId::new(run.id.as_str()).ok()?,
        tokens: RunTokens::counted(
            run.usage.input_tokens,
            run.usage.output_tokens,
            run.usage.cache_read_tokens,
            run.usage.cache_creation_tokens,
        ),
        agent: RemoteId::new(agent_id(project)).ok(),
        status: MetricRun::new(run_state(run.status)).ok()?,
        created_at: millis(run.queued_at),
        started_at: run.started_at.map(millis),
        completed_at: run.finished_at.map(millis),
    })
}

/// The read model adapter: the board, the activity and the usage of the work in a view.
pub(crate) struct WorkMetrics {
    pub(crate) view: Arc<WorkView>,
    pub(crate) roster: Roster,
}

impl WorkMetrics {
    fn issue(ticket: &Ticket, runs: Vec<BoardRun>) -> Option<BoardIssue> {
        Some(BoardIssue {
            id: RemoteId::new(ticket.key.to_string()).ok()?,
            key: IssueKey::new(ticket.key.to_string()).ok()?,
            title: Some(IssueTitle::new(&ticket.title)),
            created_at: Some(millis(ticket.created_at)),
            status: StatusKey::new(board_status(ticket.status)).ok()?,
            project: RemoteId::new(&ticket.project).ok()?,
            runs,
        })
    }
}

#[async_trait]
impl MetricsStore for WorkMetrics {
    async fn issue_cursors(
        &self,
        _scope: &StateScope,
    ) -> Result<Vec<fogon_core::metrics::domain::IssueCursor>, StateError> {
        Ok(Vec::new())
    }

    async fn store_issue(
        &self,
        _scope: &StateScope,
        _batch: fogon_core::metrics::domain::IssueBatch,
    ) -> Result<fogon_core::metrics::domain::StoreOutcome, StateError> {
        // The orchestrator keeps its own work: nothing is collected into the state any more.
        Ok(fogon_core::metrics::domain::StoreOutcome::default())
    }

    async fn runs_between(
        &self,
        _scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError> {
        let mut out = Vec::new();
        for ticket in &self.view.tickets {
            let Ok(issue_key) = IssueKey::new(ticket.key.to_string()) else {
                continue;
            };
            let (provider, model) = self.roster.model_of(&ticket.project);
            for run in self.view.runs_of(ticket) {
                let at = run.started_at.unwrap_or(run.queued_at);
                if at < since.0 || at >= until.0 {
                    continue;
                }
                let (Some(board), Ok(provider), Ok(model)) = (
                    board_run(run, &ticket.project),
                    ProviderName::new(&provider),
                    ModelId::new(&model),
                ) else {
                    continue;
                };
                out.push(StoredRun {
                    run: RemoteRun {
                        id: board.id.clone(),
                        issue: RemoteId::new(ticket.key.to_string())
                            .map_err(|error| StateError::Invalid(error.to_string()))?,
                        agent: board.agent.clone(),
                        status: board.status.clone(),
                        created_at: board.created_at,
                        started_at: board.started_at,
                        completed_at: board.completed_at,
                        usage: vec![UsageLine {
                            provider,
                            model,
                            tokens: TokenCounts {
                                input: run.usage.input_tokens,
                                output: run.usage.output_tokens,
                                cache_read: run.usage.cache_read_tokens,
                                cache_write: run.usage.cache_creation_tokens,
                            },
                        }],
                    },
                    issue_key: issue_key.clone(),
                    project: ticket.project.parse::<Name>().ok(),
                });
            }
        }
        Ok(out)
    }

    async fn board(
        &self,
        _scope: &StateScope,
        window_start: Timestamp,
    ) -> Result<Vec<BoardIssue>, StateError> {
        let mut issues = Vec::new();
        for ticket in &self.view.tickets {
            let all = self.view.runs_of(ticket);
            let latest = all.iter().map(|run| run.queued_at).max();
            let kept: Vec<BoardRun> = all
                .iter()
                .filter(|run| {
                    let ended = run.finished_at.or(run.started_at).unwrap_or(run.queued_at);
                    !run.status.is_final()
                        || ended >= window_start.0
                        || Some(run.queued_at) == latest
                })
                .filter_map(|run| board_run(run, &ticket.project))
                .collect();
            let closed = matches!(ticket.status, TicketStatus::Done | TicketStatus::Cancelled);
            let live = !closed && ticket.status != TicketStatus::Backlog;
            if (live || ticket.updated_at >= window_start.0 || !kept.is_empty() && !closed)
                && let Some(issue) = Self::issue(ticket, kept)
            {
                issues.push(issue);
            }
        }
        Ok(issues)
    }

    async fn board_timelines(
        &self,
        scope: &StateScope,
        window_start: Timestamp,
    ) -> Result<Vec<IssueTimeline>, StateError> {
        let issues = self.board(scope, window_start).await?;
        let mut timelines = Vec::new();
        for issue in issues {
            let Some(ticket) = self.view.ticket(issue.key.as_str()) else {
                continue;
            };
            // The orchestrator keeps the ticket's last change, not its history: the timeline is
            // that one change, which is what the pass and today's service read.
            let change = StatusChange {
                id: RemoteId::new(format!("{}@{}", ticket.key, ticket.updated_at))
                    .map_err(|error| StateError::Invalid(error.to_string()))?,
                at: millis(ticket.updated_at),
                from: StatusKey::new("todo")
                    .map_err(|error| StateError::Invalid(error.to_string()))?,
                to: issue.status.clone(),
            };
            timelines.push(IssueTimeline {
                issue: issue.id.clone(),
                key: issue.key.clone(),
                truncated: false,
                changes: vec![change],
            });
        }
        Ok(timelines)
    }

    async fn activity(
        &self,
        _scope: &StateScope,
        query: &ActivityQuery,
    ) -> Result<Vec<ActivityRecord>, StateError> {
        if query.projects.is_empty() || query.agents.as_ref().is_some_and(Vec::is_empty) {
            return Ok(Vec::new());
        }
        let mut rows: Vec<(i64, String, ActivityRecord)> = Vec::new();
        for ticket in &self.view.tickets {
            let Ok(project) = RemoteId::new(&ticket.project) else {
                continue;
            };
            if !query.projects.contains(&project) {
                continue;
            }
            let Ok(key) = IssueKey::new(ticket.key.to_string()) else {
                continue;
            };
            if query.issue.as_ref().is_some_and(|wanted| *wanted != key) {
                continue;
            }
            let runs = self.view.runs_of(ticket);
            let latest = runs.iter().map(|run| (run.queued_at, run.id.clone())).max();
            for run in runs {
                let Some(board) = board_run(run, &ticket.project) else {
                    continue;
                };
                if query
                    .agents
                    .as_ref()
                    .is_some_and(|agents| !board.agent.as_ref().is_some_and(|a| agents.contains(a)))
                {
                    continue;
                }
                let at = run.queued_at;
                if query.since.is_some_and(|since| at < since.0)
                    || query.until.is_some_and(|until| at >= until.0)
                {
                    continue;
                }
                if let Some(after) = &query.after
                    && !(at < after.created_at()
                        || (at == after.created_at() && run.id.as_str() < after.id()))
                {
                    continue;
                }
                let status = StatusKey::new(board_status(ticket.status))
                    .map_err(|error| StateError::Invalid(error.to_string()))?;
                let latest_of_issue = latest
                    .as_ref()
                    .is_some_and(|(at, id)| *at == run.queued_at && *id == run.id);
                if query.status.is_some_and(|wanted| {
                    wanted != activity_status(&board, status.as_str(), latest_of_issue)
                }) {
                    continue;
                }
                rows.push((
                    at,
                    run.id.to_string(),
                    ActivityRecord {
                        row_id: run.id.to_string(),
                        latest_of_issue,
                        run: board,
                        issue: ActivityIssue {
                            key: key.clone(),
                            title: Some(IssueTitle::new(&ticket.title)),
                            status,
                            project: project.clone(),
                        },
                    },
                ));
            }
        }
        rows.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
        rows.truncate(query.limit.saturating_add(1));
        Ok(rows.into_iter().map(|(_, _, record)| record).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_review_status_goes_by_the_apps_name() {
        assert_eq!(board_status(TicketStatus::InReview), "ready_for_human");
        assert_eq!(board_status(TicketStatus::InProgress), "in_progress");
        assert_eq!(board_status(TicketStatus::Todo), "todo");
    }

    #[test]
    fn a_run_status_is_in_flight_only_until_it_ends() {
        for (status, in_flight) in [
            (RunStatus::Queued, true),
            (RunStatus::Claimed, true),
            (RunStatus::Running, true),
            (RunStatus::Succeeded, false),
            (RunStatus::Failed, false),
            (RunStatus::Lost, false),
            (RunStatus::Cancelled, false),
        ] {
            let state = MetricRun::new(run_state(status)).expect("status");
            assert_eq!(state.in_flight(), in_flight, "{status:?}");
        }
    }
}
