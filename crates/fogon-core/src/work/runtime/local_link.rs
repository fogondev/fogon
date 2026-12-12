use std::sync::Arc;

use async_trait::async_trait;

use super::link::{RuntimeLink, ToolCall, ToolReply};
use crate::work::application::{
    Completion, ControlPlane, EventsAck, HeartbeatReply, NoTools, QueueWaker, RunTask, ToolHost,
    WorkError,
};
use crate::work::domain::{ClaimRequest, Run, RunEvent, RunId};

/// How long a claim waits for work before it answers "nothing" (the long-poll's cap).
pub const CLAIM_WAIT_MS: u64 = 25_000;

/// The runtime's link in the same process as the control plane (D118): the local mode calls the
/// use cases directly, with the name of the one runtime it speaks for.
#[derive(Clone)]
pub struct LocalLink {
    plane: ControlPlane,
    runtime: String,
    waker: Arc<dyn QueueWaker>,
    tools: Arc<dyn ToolHost>,
}

impl LocalLink {
    /// A link for the runtime `runtime`. `waker` is the one the control plane wakes when work
    /// may exist, so `claim` sleeps instead of spinning.
    #[must_use]
    pub fn new(plane: ControlPlane, runtime: &str, waker: Arc<dyn QueueWaker>) -> Self {
        Self {
            plane,
            runtime: runtime.to_owned(),
            waker,
            tools: Arc::new(NoTools),
        }
    }

    /// Serves the agent's tool calls with `tools` (D122): the same host an orchestrator server
    /// gives its HTTP endpoint, so a local run takes the same path.
    #[must_use]
    pub fn with_tools(mut self, tools: Arc<dyn ToolHost>) -> Self {
        self.tools = tools;
        self
    }

    /// The runtime this link speaks for.
    #[must_use]
    pub fn runtime(&self) -> &str {
        &self.runtime
    }
}

#[async_trait]
impl RuntimeLink for LocalLink {
    async fn claim(&self, request: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        if let Some(task) = self.plane.claim_once(request).await? {
            return Ok(Some(task));
        }
        self.waker.wait(CLAIM_WAIT_MS).await;
        self.plane.claim_once(request).await
    }

    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
        self.plane.heartbeat(&self.runtime).await
    }

    async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
        self.plane.start(run, &self.runtime).await
    }

    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
        self.plane.append_events(run, &self.runtime, batch).await
    }

    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
        // The same rule as the HTTP endpoint: only a run this runtime holds.
        let held = self.plane.held_run(run, &self.runtime).await?;
        Ok(self.tools.call(&held, call).await)
    }

    async fn complete(&self, run: &RunId, completion: Completion) -> Result<Run, WorkError> {
        self.plane.complete(run, &self.runtime, completion).await
    }
}
