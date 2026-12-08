//! The kitchen state, the snapshot of one collector cycle and the diff of two snapshots into
//! event payloads (the event stream of the local API). Pure functions: no I/O.

use std::collections::{BTreeMap, HashMap};

use super::{Board, BoardInput, BoardIssue, BoardRun, IssueRef, RunTokens, StationState};
use crate::factory::domain::{RemoteId, Role, Timestamp};

/// What the mascot shows: who works, whether something waits for the human or burned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitchenState {
    /// Stations that are `cooking`.
    pub agents_active: u64,
    /// An issue waits at the pass.
    pub waiting_at_pass: bool,
    /// An issue is in `blocked` now.
    pub task_blocked: bool,
    /// Every station, in factory order.
    pub stations: Vec<(String, StationState)>,
}

impl KitchenState {
    /// The state of a board built over every project.
    #[must_use]
    pub fn from_board(board: &Board) -> Self {
        Self {
            agents_active: board
                .burners
                .iter()
                .filter(|burner| burner.state == StationState::Cooking)
                .count() as u64,
            waiting_at_pass: !board.pass.is_empty(),
            task_blocked: board.today.burned > 0,
            stations: board
                .burners
                .iter()
                .map(|burner| (burner.agent.clone(), burner.state))
                .collect(),
        }
    }
}

/// A run as the contract's `Run` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunView {
    /// ID in the orchestrator.
    pub id: String,
    /// The factory name of the agent, when mapped.
    pub agent: Option<String>,
    /// The role, when known.
    pub role: Option<Role>,
    /// Status.
    pub status: String,
    /// Whether the run is not final yet.
    pub in_flight: bool,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// When it ended.
    pub completed_at: Option<Timestamp>,
    /// Its tokens.
    pub tokens: RunTokens,
}

/// Everything one successful cycle saw that events are about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    issues: BTreeMap<String, IssueRef>,
    runs: BTreeMap<String, (IssueRef, RunView)>,
    /// Run ID → the orchestrator ID of its issue (the line reads a run's work directory from it).
    run_issues: BTreeMap<String, RemoteId>,
    /// Issue key → the orchestrator ID of the issue (the pass reads its pull requests from it).
    issue_ids: BTreeMap<String, RemoteId>,
    kitchen: KitchenState,
}

impl Snapshot {
    /// Builds the snapshot from the cycle's input and the board built from it with no project
    /// filter. Issues of a project that is not in the factory are left out, as the board does.
    #[must_use]
    pub fn build(input: &BoardInput<'_>, board: &Board) -> Self {
        let names: HashMap<&RemoteId, &str> = input
            .projects
            .iter()
            .map(|project| (&project.remote_id, project.name.as_str()))
            .collect();
        let agents: HashMap<&RemoteId, &str> = input
            .agents
            .iter()
            .map(|agent| (&agent.remote_id, agent.name.as_str()))
            .collect();
        let mut issues = BTreeMap::new();
        let mut runs = BTreeMap::new();
        let mut run_issues = BTreeMap::new();
        let mut issue_ids = BTreeMap::new();
        for issue in input.issues {
            let Some(project) = names.get(&issue.project) else {
                continue;
            };
            let reference = issue_ref(issue, project);
            for run in &issue.runs {
                runs.insert(
                    run.id.to_string(),
                    (reference.clone(), run_view(run, &agents)),
                );
                run_issues.insert(run.id.to_string(), issue.id.clone());
            }
            issue_ids.insert(reference.key.clone(), issue.id.clone());
            issues.insert(reference.key.clone(), reference);
        }
        Self {
            issues,
            runs,
            run_issues,
            issue_ids,
            kitchen: KitchenState::from_board(board),
        }
    }

    /// Every run with its issue's orchestrator ID and the issue as the board shows it, by run ID.
    pub fn runs(&self) -> impl Iterator<Item = (&RunView, &RemoteId, &IssueRef)> {
        self.runs.iter().filter_map(|(id, (issue, run))| {
            self.run_issues
                .get(id)
                .map(|issue_id| (run, issue_id, issue))
        })
    }

    /// Every issue the board shows, with its orchestrator ID, in key order.
    pub fn issues(&self) -> impl Iterator<Item = (&IssueRef, &RemoteId)> {
        self.issues
            .iter()
            .filter_map(|(key, issue)| self.issue_ids.get(key).map(|id| (issue, id)))
    }

    /// The issue with this key and its orchestrator ID.
    #[must_use]
    pub fn issue(&self, key: &str) -> Option<(&IssueRef, &RemoteId)> {
        Some((self.issues.get(key)?, self.issue_ids.get(key)?))
    }

    /// The kitchen state of this snapshot.
    #[must_use]
    pub fn kitchen(&self) -> &KitchenState {
        &self.kitchen
    }
}

fn issue_ref(issue: &BoardIssue, project: &str) -> IssueRef {
    IssueRef {
        key: issue.key.to_string(),
        title: issue.title.as_ref().map(ToString::to_string),
        project: project.to_owned(),
        status: issue.status.to_string(),
    }
}

/// A run as the contract's `Run` shows it; `agents` maps orchestrator agent IDs to factory names.
#[must_use]
pub fn run_view<S: std::hash::BuildHasher>(
    run: &BoardRun,
    agents: &HashMap<&RemoteId, &str, S>,
) -> RunView {
    RunView {
        id: run.id.to_string(),
        agent: run
            .agent
            .as_ref()
            .and_then(|agent| agents.get(agent))
            .map(|name| (*name).to_owned()),
        role: run.role,
        status: run.status.as_str().to_owned(),
        in_flight: run.status.in_flight(),
        created_at: run.created_at,
        started_at: run.started_at,
        completed_at: run.completed_at,
        tokens: run.tokens,
    }
}

/// What changed between two cycles, one payload per event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventPayload {
    /// `issue.added`.
    IssueAdded(IssueRef),
    /// `issue.status_changed`: the issue (with its new status) and the old status.
    IssueStatusChanged {
        /// The issue now.
        issue: IssueRef,
        /// The status before.
        from: String,
    },
    /// `run.started`.
    RunStarted {
        /// The run's issue.
        issue: IssueRef,
        /// The run.
        run: RunView,
    },
    /// `run.finished`.
    RunFinished {
        /// The run's issue.
        issue: IssueRef,
        /// The run.
        run: RunView,
    },
    /// `station.changed`.
    StationChanged {
        /// The agent.
        agent: String,
        /// The state before.
        from: StationState,
        /// The state now.
        to: StationState,
    },
    /// `kitchen.changed`, with the whole state.
    KitchenChanged(KitchenState),
}

/// The events that take `previous` to `next`, in this order: `issue.added`,
/// `issue.status_changed`, `run.started` and `run.finished` (by creation time, then id),
/// `station.changed` and `kitchen.changed`. Equal snapshots give none.
#[must_use]
pub fn diff(previous: &Snapshot, next: &Snapshot) -> Vec<EventPayload> {
    let mut events = Vec::new();
    for (key, issue) in &next.issues {
        if !previous.issues.contains_key(key) {
            events.push(EventPayload::IssueAdded(issue.clone()));
        }
    }
    for (key, issue) in &next.issues {
        if let Some(before) = previous.issues.get(key)
            && before.status != issue.status
        {
            events.push(EventPayload::IssueStatusChanged {
                issue: issue.clone(),
                from: before.status.clone(),
            });
        }
    }
    let mut runs: Vec<&(IssueRef, RunView)> = Vec::new();
    for (id, entry) in &next.runs {
        let was_in_flight = previous.runs.get(id).map(|(_, run)| run.in_flight);
        let started = was_in_flight.is_none() && entry.1.in_flight;
        let finished = !entry.1.in_flight && was_in_flight != Some(false);
        if started || finished {
            runs.push(entry);
        }
    }
    runs.sort_by(|a, b| (a.1.created_at, &a.1.id).cmp(&(b.1.created_at, &b.1.id)));
    for (issue, run) in runs {
        let (issue, run) = (issue.clone(), run.clone());
        events.push(if run.in_flight {
            EventPayload::RunStarted { issue, run }
        } else {
            EventPayload::RunFinished { issue, run }
        });
    }
    for (agent, to) in &next.kitchen.stations {
        let before = previous
            .kitchen
            .stations
            .iter()
            .find(|(name, _)| name == agent);
        if let Some((_, from)) = before
            && from != to
        {
            events.push(EventPayload::StationChanged {
                agent: agent.clone(),
                from: *from,
                to: *to,
            });
        }
    }
    if previous.kitchen != next.kitchen {
        events.push(EventPayload::KitchenChanged(next.kitchen.clone()));
    }
    events
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
