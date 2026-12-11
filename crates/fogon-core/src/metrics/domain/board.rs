//! The service board (screen 3 of the desktop app): the rail, the burners, the pass and today's
//! service, built from what the state keeps. Pure functions: no I/O.

use std::collections::HashMap;
use std::fmt;

use super::{Gate, IssueKey, IssueTimeline, RunStatus, StatusKey, rejections};
use crate::factory::domain::{AgentState, ProjectState, RemoteId, Role, Timestamp};
use crate::shared::domain::is_cf;

/// The longest title kept, in characters.
const MAX_TITLE: usize = 200;
/// A station that finished a run less than this long ago is `handed_off`.
const HANDED_OFF_MILLIS: i64 = 10 * 60 * 1000;

/// The title of an issue: untrusted text, kept escaped and cut. Hidden and control characters
/// are written as `<U+XXXX>`, a line break or a tab becomes a space (a title is one line), and
/// at most 200 characters are kept (counted as characters, never as bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueTitle(String);

impl IssueTitle {
    /// Escapes and cuts `raw`.
    #[must_use]
    pub fn new(raw: &str) -> Self {
        let escaped: String = raw
            .chars()
            .map(|c| match c {
                '\n' | '\t' | '\u{2028}' | '\u{2029}' => " ".to_owned(),
                c if c.is_control() || is_cf(c) => format!("<U+{:04X}>", u32::from(c)),
                c => c.to_string(),
            })
            .collect();
        Self(escaped.chars().take(MAX_TITLE).collect())
    }

    /// The title.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IssueTitle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a station is doing (the first matching rule wins, see [`station_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StationState {
    /// The agent has a run that is running.
    Cooking,
    /// The agent has a run that is in flight but not running yet.
    Listening,
    /// The issue of the agent's latest run waits for the human.
    WaitingOnYou,
    /// The agent's latest run finished less than ten minutes ago.
    HandedOff,
    /// None of the above.
    Idle,
}

impl StationState {
    /// The name the API uses.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Cooking => "cooking",
            Self::Listening => "listening",
            Self::WaitingOnYou => "waiting_on_you",
            Self::HandedOff => "handed_off",
            Self::Idle => "idle",
        }
    }
}

/// The token sums of one run (the contract's `Tokens`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunTokens {
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Cache read tokens.
    pub cache_read: u64,
    /// Cache write tokens.
    pub cache_write: u64,
    /// The sum of the four (saturating), or none when the run has no usage row yet.
    pub total: Option<u64>,
}

impl RunTokens {
    /// The largest count served: `i64::MAX`, what the contract's integers and the state hold.
    pub const MAX: u64 = i64::MAX as u64;

    /// The sums of a run that has usage rows. Every count and the total saturate at
    /// [`RunTokens::MAX`].
    #[must_use]
    pub fn counted(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Self {
        let cap = |value: u64| value.min(Self::MAX);
        Self {
            input: cap(input),
            output: cap(output),
            cache_read: cap(cache_read),
            cache_write: cap(cache_write),
            total: Some(cap(input
                .saturating_add(output)
                .saturating_add(cache_read)
                .saturating_add(cache_write))),
        }
    }
}

/// A run, as the board needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardRun {
    /// ID in the orchestrator.
    pub id: RemoteId,
    /// The role it ran as, when known.
    pub role: Option<Role>,
    /// The tokens it used.
    pub tokens: RunTokens,
    /// The agent that ran it, when known.
    pub agent: Option<RemoteId>,
    /// Status.
    pub status: RunStatus,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// When it ended.
    pub completed_at: Option<Timestamp>,
}

/// An issue with its runs, as the board needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardIssue {
    /// ID in the orchestrator.
    pub id: RemoteId,
    /// Human key.
    pub key: IssueKey,
    /// Title, once collected after the title migration.
    pub title: Option<IssueTitle>,
    /// When the issue was created, when known.
    pub created_at: Option<Timestamp>,
    /// Current status.
    pub status: StatusKey,
    /// The project (orchestrator ID).
    pub project: RemoteId,
    /// Every run of the issue.
    pub runs: Vec<BoardRun>,
}

/// An issue as the board shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRef {
    /// Human key.
    pub key: String,
    /// Escaped and cut title.
    pub title: Option<String>,
    /// Project name.
    pub project: String,
    /// Current status.
    pub status: String,
}

/// An issue waiting in the rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailItem {
    /// The issue.
    pub issue: IssueRef,
    /// When it was created (the ticket was fired).
    pub fired_at: Option<Timestamp>,
    /// The project's home repository.
    pub repo: String,
}

/// One station of the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Burner {
    /// Agent name.
    pub agent: String,
    /// Its role.
    pub role: Role,
    /// What it is doing.
    pub state: StationState,
    /// The issue of its in-flight run, else of its latest run.
    pub issue: Option<IssueRef>,
    /// Seconds since the in-flight run started.
    pub on_burner_seconds: Option<i64>,
}

/// An issue waiting at the pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassItem {
    /// The issue.
    pub issue: IssueRef,
    /// Linked pull requests as last fetched.
    pub pr_count: u64,
    /// Seconds since it entered `ready_for_human`.
    pub waiting_seconds: Option<i64>,
}

/// The counts of the local day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Today {
    /// Status changes into `done`.
    pub served: u64,
    /// Rejections: changes from a gate back to its earlier step.
    pub sent_back: u64,
    /// Issues in `blocked` now.
    pub burned: u64,
}

/// The board.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Board {
    /// Issues in `todo`, oldest first.
    pub rail: Vec<RailItem>,
    /// One per agent.
    pub burners: Vec<Burner>,
    /// Issues in `ready_for_human`, oldest first.
    pub pass: Vec<PassItem>,
    /// Today's service.
    pub today: Today,
}

/// Everything [`build_board`] reads.
pub struct BoardInput<'a> {
    /// The projects of the factory.
    pub projects: &'a [ProjectState],
    /// The agents of the factory.
    pub agents: &'a [AgentState],
    /// Every collected issue with its runs.
    pub issues: &'a [BoardIssue],
    /// The status changes of every issue.
    pub timelines: &'a [IssueTimeline],
    /// The steps work can be sent back from.
    pub gates: &'a [Gate],
    /// The current time.
    pub now: Timestamp,
    /// The local day, `[start, end)`.
    pub day: (Timestamp, Timestamp),
    /// Only the issues of this project, in the rail, the pass and today's counts.
    pub project: Option<&'a RemoteId>,
}

/// The state of a station, first match wins: `cooking` (a run is running), `listening` (a run is
/// in flight), `waiting_on_you` (the issue of the latest run is in `ready_for_human` or
/// `blocked`), `handed_off` (the latest run finished less than ten minutes ago), else `idle`.
/// `runs` are the agent's runs, each with the status of its issue.
#[must_use]
pub fn station_state(runs: &[(&BoardRun, &StatusKey)], now: Timestamp) -> StationState {
    if runs.iter().any(|(run, _)| run.status.as_str() == "running") {
        return StationState::Cooking;
    }
    if runs.iter().any(|(run, _)| run.status.in_flight()) {
        return StationState::Listening;
    }
    let Some((latest, issue_status)) = latest(runs) else {
        return StationState::Idle;
    };
    if matches!(issue_status.as_str(), "ready_for_human" | "blocked") {
        return StationState::WaitingOnYou;
    }
    match latest.completed_at {
        Some(end) if now.0 - end.0 < HANDED_OFF_MILLIS => StationState::HandedOff,
        _ => StationState::Idle,
    }
}

fn latest<'a>(runs: &[(&'a BoardRun, &'a StatusKey)]) -> Option<(&'a BoardRun, &'a StatusKey)> {
    runs.iter()
        .copied()
        .max_by_key(|(run, _)| (run.created_at, run.started_at))
}

fn seconds_since(now: Timestamp, at: Timestamp) -> i64 {
    (now.0 - at.0).max(0) / 1000
}

/// Builds the board.
#[must_use]
pub fn build_board(input: &BoardInput<'_>) -> Board {
    let names: HashMap<&RemoteId, &ProjectState> =
        input.projects.iter().map(|p| (&p.remote_id, p)).collect();
    let reference = |issue: &BoardIssue| {
        names.get(&issue.project).map(|project| IssueRef {
            key: issue.key.to_string(),
            title: issue.title.as_ref().map(ToString::to_string),
            project: project.name.to_string(),
            status: issue.status.to_string(),
        })
    };
    let wanted = |issue: &&BoardIssue| {
        input
            .project
            .is_none_or(|project| *project == issue.project)
    };

    let mut rail: Vec<(&BoardIssue, RailItem)> = input
        .issues
        .iter()
        .filter(wanted)
        .filter(|issue| issue.status.as_str() == "todo")
        .filter_map(|issue| {
            let project = names.get(&issue.project)?;
            Some((
                issue,
                RailItem {
                    issue: reference(issue)?,
                    fired_at: issue.created_at,
                    repo: project.home_repo.clone(),
                },
            ))
        })
        .collect();
    // Oldest first; an unknown creation time goes last, then by key.
    rail.sort_by_key(|(issue, item)| (item.fired_at.is_none(), item.fired_at, issue.key.clone()));

    let entered: HashMap<&RemoteId, Timestamp> = input
        .timelines
        .iter()
        .filter_map(|timeline| {
            let at = timeline
                .changes
                .iter()
                .filter(|change| change.to.as_str() == "ready_for_human")
                .map(|change| change.at)
                .max()?;
            Some((&timeline.issue, at))
        })
        .collect();
    let mut pass: Vec<(Option<Timestamp>, &BoardIssue, IssueRef)> = input
        .issues
        .iter()
        .filter(wanted)
        .filter(|issue| issue.status.as_str() == "ready_for_human")
        .filter_map(|issue| Some((entered.get(&issue.id).copied(), issue, reference(issue)?)))
        .collect();
    pass.sort_by_key(|(at, issue, _)| (at.is_none(), *at, issue.key.clone()));

    Board {
        rail: rail.into_iter().map(|(_, item)| item).collect(),
        burners: burners(input, &reference),
        pass: pass
            .into_iter()
            .map(|(at, _, issue)| PassItem {
                issue,
                pr_count: 0,
                waiting_seconds: at.map(|at| seconds_since(input.now, at)),
            })
            .collect(),
        today: today(input, wanted),
    }
}

fn burners(
    input: &BoardInput<'_>,
    reference: &dyn Fn(&BoardIssue) -> Option<IssueRef>,
) -> Vec<Burner> {
    input
        .agents
        .iter()
        // The Brigade view shows role stations; a project's agent has no role (D105, E4).
        .filter_map(|agent| Some((agent, agent.role?)))
        .map(|(agent, role)| {
            let runs: Vec<(&BoardRun, &BoardIssue)> = input
                .issues
                .iter()
                .flat_map(|issue| issue.runs.iter().map(move |run| (run, issue)))
                .filter(|(run, _)| run.agent.as_ref() == Some(&agent.remote_id))
                .collect();
            let statuses: Vec<(&BoardRun, &StatusKey)> = runs
                .iter()
                .map(|(run, issue)| (*run, &issue.status))
                .collect();
            // The run on the burner: a running one first, else any in flight, newest first.
            let current = runs
                .iter()
                .filter(|(run, _)| run.status.in_flight())
                .max_by_key(|(run, _)| {
                    (
                        run.status.as_str() == "running",
                        run.created_at,
                        run.started_at,
                    )
                })
                .copied();
            let shown = current.or_else(|| {
                runs.iter()
                    .copied()
                    .max_by_key(|(run, _)| (run.created_at, run.started_at))
            });
            Burner {
                agent: agent.name.to_string(),
                role,
                state: station_state(&statuses, input.now),
                issue: shown.and_then(|(_, issue)| reference(issue)),
                on_burner_seconds: current
                    .and_then(|(run, _)| run.started_at)
                    .map(|at| seconds_since(input.now, at)),
            }
        })
        .collect()
}

fn today(input: &BoardInput<'_>, wanted: impl Fn(&&BoardIssue) -> bool) -> Today {
    let (start, end) = input.day;
    let ours: Vec<&BoardIssue> = input.issues.iter().filter(wanted).collect();
    let in_scope: Vec<IssueTimeline> = input
        .timelines
        .iter()
        .filter(|timeline| ours.iter().any(|issue| issue.id == timeline.issue))
        .cloned()
        .collect();
    let served = in_scope
        .iter()
        .flat_map(|timeline| &timeline.changes)
        .filter(|change| change.to.as_str() == "done" && change.at >= start && change.at < end)
        .count() as u64;
    Today {
        served,
        sent_back: rejections(&in_scope, input.gates, start, end)
            .values()
            .sum(),
        burned: ours
            .iter()
            .filter(|issue| issue.status.as_str() == "blocked")
            .count() as u64,
    }
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
