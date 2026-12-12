use async_trait::async_trait;

use crate::work::application::{Completion, EventsAck, HeartbeatReply, RunTask, WorkError};
use crate::work::domain::{ClaimRequest, Run, RunEvent, RunId, RunSecret};

/// One call from the agent to one of its work tools (`get_ticket`, `deliver_result`,
/// `report_problem`, `link_pr`, the memory tools), relayed by the runtime's gateway (D122).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    /// The tool's name.
    pub tool: String,
    /// Its arguments, as the JSON text the agent sent.
    pub arguments: String,
}

/// The control plane's answer to a [`ToolCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolReply {
    /// The answer, as JSON text for the agent.
    pub content: String,
    /// Whether the call failed (the agent sees it as a tool error).
    pub is_error: bool,
}

/// The runtime's connection to the control plane. Every call names the runtime implicitly: the
/// link is bound to one registered runtime (its name in local mode, its token over HTTP), and the
/// control plane only answers for runs that runtime holds.
///
/// The methods mirror the protocol of `.fogon/contracts/orchestrator.yaml` (R3): `claim` is the
/// long-poll, `heartbeat` renews every lease the runtime holds, `events` sends an ordered batch.
#[async_trait]
pub trait RuntimeLink: Send + Sync {
    /// Waits up to the link's long-poll limit for a run the runtime can take.
    ///
    /// # Errors
    /// [`WorkError`] when the control plane cannot be reached or refuses the runtime.
    async fn claim(&self, request: &ClaimRequest) -> Result<Option<RunTask>, WorkError>;

    /// Renews the leases of the runs the runtime holds; the reply names runs to stop or lost.
    ///
    /// # Errors
    /// [`WorkError`] when the control plane cannot be reached.
    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError>;

    /// The agent started: the run goes to `running`.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] when the runtime no longer holds the run.
    async fn start(&self, run: &RunId) -> Result<Run, WorkError>;

    /// Sends the next ordered batch of the run's events.
    ///
    /// # Errors
    /// [`WorkError::Domain`] with the expected seq on a gap; [`WorkError::LeaseLost`].
    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError>;

    /// Relays one agent tool call for a run the runtime holds.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`]; [`WorkError`] when the control plane cannot be reached.
    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError>;

    /// The secrets of a run the runtime holds, with this runtime's own ciphertext of each (S6).
    /// The default has none: a link that does not reach an orchestrator with secrets (the local
    /// mode) gives a run none.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] when the runtime no longer holds the run; [`WorkError`] when the
    /// control plane cannot be reached.
    async fn secrets(&self, run: &RunId) -> Result<Vec<RunSecret>, WorkError> {
        let _ = run;
        Ok(Vec::new())
    }

    /// Closes the run.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] when the runtime no longer holds the run.
    async fn complete(&self, run: &RunId, completion: Completion) -> Result<Run, WorkError>;
}
