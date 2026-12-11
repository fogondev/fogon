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

/// Runs an already built [`Invocation`] in an isolated environment (D120): `sbx`, `docker` or
/// `host`. It knows nothing of Claude or tickets.
#[async_trait]
pub trait Launcher: Send + Sync {
    /// Starts the process.
    ///
    /// # Errors
    /// [`LaunchError`] when the environment cannot start it.
    async fn launch(&self, invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError>;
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
