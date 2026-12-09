//! What the guard reads about an issue before it lets a status move through (ADR 0019).

use async_trait::async_trait;

use crate::factory::application::OrchestratorError;
use crate::factory::domain::RemoteId;
use crate::workflow::domain::IssueThread;
use crate::workflow::domain::transitions::{History, MoveIssue};

/// A read that failed: a fixed line with no token, body or comment text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadFailure(pub &'static str);

/// The orchestrator side of the reads, with the run's own token.
#[async_trait]
pub trait MoveSource: Send + Sync {
    /// The issue named by `word`, a key or a UUID.
    async fn move_issue(&self, word: &str) -> Result<MoveIssue, OrchestratorError>;
    /// Every comment of the issue; `truncated` when some were left out.
    async fn move_thread(&self, id: &RemoteId) -> Result<IssueThread, OrchestratorError>;
    /// The `status_changed` activities of the issue.
    async fn move_history(&self, id: &RemoteId) -> Result<History, OrchestratorError>;
}

/// The same reads for the synchronous guard.
pub trait MoveReader: Send + Sync {
    /// The issue named by `word`.
    ///
    /// # Errors
    /// [`ReadFailure`] when it cannot be read.
    fn issue(&self, word: &str) -> Result<MoveIssue, ReadFailure>;
    /// Every comment of the issue.
    ///
    /// # Errors
    /// [`ReadFailure`] when they cannot be read.
    fn thread(&self, id: &RemoteId) -> Result<IssueThread, ReadFailure>;
    /// The status history of the issue.
    ///
    /// # Errors
    /// [`ReadFailure`] when it cannot be read.
    fn history(&self, id: &RemoteId) -> Result<History, ReadFailure>;
}
