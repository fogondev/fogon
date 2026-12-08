//! The activity read model: the runs of the factory, newest first, with the status the desktop
//! app shows for each. Pure functions and values: no I/O.

use std::fmt;

use super::{BoardRun, IssueKey, IssueTitle, StatusKey};
use crate::factory::domain::{RemoteId, Timestamp};

/// The statuses of the brigade workflow that close an issue.
pub const CLOSED_STATUSES: [&str; 2] = ["done", "cancelled"];

/// How far back the board read goes besides live work: a day, which covers the local day, the
/// ten minutes a station stays `handed_off` and the longest poll interval.
pub const BOARD_WINDOW_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// The statuses of the issue that hand it to the human.
const WAITING_STATUSES: [&str; 2] = ["ready_for_human", "blocked"];

/// What the activity screen shows for a run (the contract's `activity_status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityStatus {
    /// The run handed its issue to the human.
    WaitingOnYou,
    /// The run is in flight.
    Running,
    /// The run failed or was cancelled.
    Failed,
    /// The run completed.
    Completed,
}

impl ActivityStatus {
    /// The name the API uses.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::WaitingOnYou => "waiting_on_you",
            Self::Running => "running",
            Self::Failed => "failed",
            Self::Completed => "completed",
        }
    }

    /// The status named `text`, if it is one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::WaitingOnYou,
            Self::Running,
            Self::Failed,
            Self::Completed,
        ]
        .into_iter()
        .find(|status| status.id() == text)
    }
}

/// Whether an issue in `status` waits for the human.
#[must_use]
pub fn waits_for_human(status: &str) -> bool {
    WAITING_STATUSES.contains(&status)
}

/// The status of a run, first match wins: `running` when it is in flight; `waiting_on_you` when
/// it is the latest run of its issue and the issue waits for the human; `completed` when it
/// completed; else `failed`.
#[must_use]
pub fn activity_status(
    run: &BoardRun,
    issue_status: &str,
    latest_of_issue: bool,
) -> ActivityStatus {
    if run.status.in_flight() {
        ActivityStatus::Running
    } else if latest_of_issue && waits_for_human(issue_status) {
        ActivityStatus::WaitingOnYou
    } else if run.status.as_str() == "completed" {
        ActivityStatus::Completed
    } else {
        ActivityStatus::Failed
    }
}

/// Whole seconds a run took: `completed - started` when it ended, `now - started` while in
/// flight. `None` without the times needed or when the result would be negative.
#[must_use]
pub fn duration_seconds(run: &BoardRun, now: Timestamp) -> Option<u64> {
    let started = run.started_at?;
    let end = if run.status.in_flight() {
        now.0
    } else {
        run.completed_at?.0
    };
    let millis = u64::try_from(end.checked_sub(started.0)?).ok()?;
    Some(millis / 1000)
}

/// A position in the activity order: the creation time and the row id of the last run served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityCursor {
    created_at: i64,
    id: String,
}

impl ActivityCursor {
    /// The largest creation time a cursor holds (15 digits).
    const MAX_MILLIS: i64 = 999_999_999_999_999;

    /// The position of a run. A creation time below 0 or above 15 digits is clamped.
    #[must_use]
    pub fn new(created_at: i64, id: impl Into<String>) -> Self {
        Self {
            created_at: created_at.clamp(0, Self::MAX_MILLIS),
            id: id.into(),
        }
    }

    /// Parses `v1.<created_at millis>.<row id>`; the whole text is checked before any number is
    /// read, and the row id must be a UUID v7 in lowercase.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix("v1.")?;
        let (millis, id) = rest.split_once('.')?;
        let digits = (1..=15).contains(&millis.len()) && millis.bytes().all(|b| b.is_ascii_digit());
        if !digits || !is_uuid_v7(id) {
            return None;
        }
        Some(Self {
            created_at: millis.parse().ok()?,
            id: id.to_owned(),
        })
    }

    /// The creation time of the last run served.
    #[must_use]
    pub fn created_at(&self) -> i64 {
        self.created_at
    }

    /// The row id of the last run served.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl fmt::Display for ActivityCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v1.{}.{}", self.created_at, self.id)
    }
}

fn is_uuid_v7(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    let lengths = [8, 4, 4, 4, 12];
    groups.len() == 5
        && groups.iter().zip(lengths).all(|(group, length)| {
            group.len() == length
                && group
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        && groups[2].starts_with('7')
        && matches!(groups[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b')
}

/// What a page of runs is read with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityQuery {
    /// Only runs of these orchestrator agents; an empty list matches nothing.
    pub agents: Option<Vec<RemoteId>>,
    /// Only runs of this issue.
    pub issue: Option<IssueKey>,
    /// Only runs with this status.
    pub status: Option<ActivityStatus>,
    /// Only runs created at or after this.
    pub since: Option<Timestamp>,
    /// Only runs created before this.
    pub until: Option<Timestamp>,
    /// Only runs of issues of these projects (the factory's); an empty list matches nothing.
    pub projects: Vec<RemoteId>,
    /// Only runs after this position in the order.
    pub after: Option<ActivityCursor>,
    /// The most runs to return (the store may read one more).
    pub limit: usize,
}

/// The issue of an activity record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityIssue {
    /// Human key.
    pub key: IssueKey,
    /// Title, when collected.
    pub title: Option<IssueTitle>,
    /// Current status.
    pub status: StatusKey,
    /// The project (orchestrator ID).
    pub project: RemoteId,
}

/// One stored run as the activity read returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityRecord {
    /// The run, with its token sums.
    pub run: BoardRun,
    /// Fogón's own row id of the run (the cursor's tie-breaker).
    pub row_id: String,
    /// Its issue.
    pub issue: ActivityIssue,
    /// Whether no run of the same issue is newer in the activity order.
    pub latest_of_issue: bool,
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;
