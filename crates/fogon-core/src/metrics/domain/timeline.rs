//! The status changes of an issue, as the orchestrator's activity log records them.

use super::StatusKey;
use crate::factory::domain::{RemoteId, Timestamp};

/// One change of the status of an issue, as the activity log records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusChange {
    /// ID of the activity in the orchestrator.
    pub id: RemoteId,
    /// When it happened.
    pub at: Timestamp,
    /// The status the issue left.
    pub from: StatusKey,
    /// The status it entered.
    pub to: StatusKey,
}

/// What the orchestrator says about the status changes of one issue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline {
    /// Valid status changes.
    pub changes: Vec<StatusChange>,
    /// One warning per refused record.
    pub skipped: Vec<String>,
    /// Whether the orchestrator cut the activity log (older changes may be missing).
    pub truncated: bool,
}

/// The stored status changes of one issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueTimeline {
    /// The issue (orchestrator ID).
    pub issue: RemoteId,
    /// The human key of the issue.
    pub key: super::IssueKey,
    /// Whether the orchestrator cut the log when it was collected.
    pub truncated: bool,
    /// Its status changes.
    pub changes: Vec<StatusChange>,
}
