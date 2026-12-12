use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use super::invocation::Invocation;

/// Why a process could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cannot launch the agent: {0}")]
pub struct LaunchError(pub String);

/// How a process ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessExit {
    /// Its exit code; none when a signal ended it.
    pub code: Option<i32>,
    /// The end of what it wrote on stderr, cut.
    pub stderr_tail: String,
}

impl ProcessExit {
    /// Whether it exited with code 0.
    #[must_use]
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

/// Who a run belongs to (D141): the workspace, the agent and the project it runs for. A launcher
/// that keeps an environment per owner (the `sbx` microVM of a workspace, agent and project) reads
/// it; the others ignore it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOwner {
    /// The workspace of the project.
    pub workspace: String,
    /// The agent that runs the ticket.
    pub agent: String,
    /// The project.
    pub project: String,
    /// A script a launcher runs once when it makes a new environment. The executor leaves it
    /// none: the `before_start` scripts of a run's guardrails run on every run through the
    /// launcher itself, inside the same isolation as the agent (T4.2).
    pub before_start: Option<String>,
    /// The image the environment starts from (the agent's `sandbox.image`, T3.7); none: the
    /// machine's own. A launcher that does not make environments from images ignores it.
    pub image: Option<String>,
}

/// Runs an already built [`Invocation`] in an isolated environment (D120): `sbx`, `docker` or
/// `host`. It knows nothing of Claude or tickets.
#[async_trait]
pub trait Launcher: Send + Sync {
    /// Starts the process.
    ///
    /// # Errors
    /// [`LaunchError`] when the environment cannot start it.
    async fn launch(&self, invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError>;

    /// Starts the process for the run of `owner`. The default ignores the owner: `host` and
    /// `docker` keep one process or container per run.
    ///
    /// # Errors
    /// [`LaunchError`] when the environment cannot start it.
    async fn launch_for(
        &self,
        invocation: &Invocation,
        owner: &RunOwner,
    ) -> Result<Box<dyn Process>, LaunchError> {
        let _ = owner;
        self.launch(invocation).await
    }
}

/// A running process: its output lines, its end and the way to stop it.
#[async_trait]
pub trait Process: Send {
    /// The next line of stdout; `None` once it closed. Safe to drop mid-wait: no line is lost.
    async fn next_line(&mut self) -> Option<String>;

    /// Waits for the process to end.
    async fn wait(&mut self) -> ProcessExit;

    /// The handle that stops it, usable while another task reads its lines.
    fn canceller(&self) -> Arc<dyn Canceller>;
}

/// Stops a process: SIGTERM to its whole group, then SIGKILL after the grace.
#[async_trait]
pub trait Canceller: Send + Sync {
    /// Asks it to end and kills it once `grace` passes; a zero grace kills at once. Returns when
    /// the process is gone or the attempt is over.
    async fn terminate(&self, grace: Duration);
}
