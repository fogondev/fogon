//! Waking an agent run again later, for what memory learns once an issue is finished (D71).

use async_trait::async_trait;

use crate::factory::application::OrchestratorError;
use crate::factory::domain::RemoteId;

/// The wakeups of the issues an agent run works on. Implemented by the orchestrator adapter with
/// the run's own credential, so a run can wake no one its agent could not.
#[async_trait]
pub trait IssueWakeups: Send + Sync {
    /// Whether `agent` already has a wakeup for when `issue` reaches `status`, enabled or spent.
    async fn waits_for_status(
        &self,
        issue: &RemoteId,
        agent: &RemoteId,
        status: &str,
    ) -> Result<bool, OrchestratorError>;

    /// Wakes `agent` once, with `instruction`, when `issue` reaches `status`. Each call adds a
    /// wakeup: ask [`IssueWakeups::waits_for_status`] first.
    async fn wake_at_status(
        &self,
        issue: &RemoteId,
        agent: &RemoteId,
        status: &str,
        instruction: &str,
    ) -> Result<(), OrchestratorError>;
}
