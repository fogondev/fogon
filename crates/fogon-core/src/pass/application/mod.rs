//! The port the pass needs: the pull requests Multica linked to an issue.

use async_trait::async_trait;

use super::domain::LinkedRow;
use crate::factory::domain::RemoteId;

/// Why the linked pull requests could not be read. The orchestrator's text is never kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkedPrsError {
    /// The orchestrator does not show the issue.
    #[error("the orchestrator does not show this issue")]
    NotFound,
    /// Any other failure: unreachable, refused, an answer over the cap or not as expected.
    #[error("the linked pull requests could not be read from the orchestrator")]
    Failed,
}

/// The rows read, and how many the adapter dropped for not being shaped as a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinkedList {
    /// The rows that are well formed.
    pub rows: Vec<LinkedRow>,
    /// Rows dropped by the adapter (another provider, an invalid owner, name or number).
    pub dropped: usize,
}

/// Port to the orchestrator's list of an issue's linked pull requests (`fogon-multica`). Read only.
#[async_trait]
pub trait LinkedPrs: Send + Sync {
    /// The pull requests linked to the issue.
    ///
    /// # Errors
    /// [`LinkedPrsError`] when the list cannot be read.
    async fn linked(&self, issue: &RemoteId) -> Result<LinkedList, LinkedPrsError>;
}

/// Why a pull request was not merged. GitHub's text is never kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the pull request was not merged")]
pub struct MergeError;

/// Port to the forge's merge (`fogon-github`), run as the human. The merge is a merge commit at
/// exactly `head_sha`: when the head moved, or a rule of the repository does not allow it, the
/// forge refuses and nothing is merged. It never bypasses the repository's rules.
#[async_trait]
pub trait PullMerger: Send + Sync {
    /// Merges pull request `number` of `repo` (`owner/name`) when its head is `head_sha`.
    ///
    /// # Errors
    /// [`MergeError`] when the forge did not merge it, or the answer is not known.
    async fn merge(&self, repo: &str, number: u64, head_sha: &str) -> Result<(), MergeError>;
}

/// Port to the orchestrator's last move of an issue, which the gates' port refuses (`done`).
#[async_trait]
pub trait IssueDone: Send + Sync {
    /// Moves the issue to `done`.
    ///
    /// # Errors
    /// [`crate::factory::application::OrchestratorError`] when the orchestrator does not do it.
    async fn mark_done(
        &self,
        issue: &RemoteId,
    ) -> Result<(), crate::factory::application::OrchestratorError>;
}
