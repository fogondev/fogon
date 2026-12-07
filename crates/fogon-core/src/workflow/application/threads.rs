//! Reading issue threads, for what memory may learn from them.

use async_trait::async_trait;

use crate::factory::application::OrchestratorError;
use crate::factory::domain::RemoteId;
use crate::workflow::domain::{IssueRef, IssueThread};

/// Read access to the issues an agent run works on. Implemented by the orchestrator adapter
/// with the run's own credential, so it can read no more than the agent itself.
#[async_trait]
pub trait IssueThreads: Send + Sync {
    /// The issue the run `run` of the agent `agent` works on.
    async fn run_issue(
        &self,
        agent: &RemoteId,
        run: &RemoteId,
    ) -> Result<IssueRef, OrchestratorError>;

    /// The issue's creator and comments, oldest first.
    async fn thread(&self, issue: &RemoteId) -> Result<IssueThread, OrchestratorError>;

    /// The brigade role of an agent: the `id` of the role pack its instructions start with,
    /// if they start with one.
    async fn agent_role(&self, agent: &RemoteId) -> Result<Option<String>, OrchestratorError>;
}
