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
    /// The install commands of the agent's `stdio` MCP servers (S7, T3.5): a launcher that keeps
    /// an environment per owner runs them once, when it makes the environment, never per run.
    pub mcp_installs: Vec<McpInstall>,
    /// The hosts the environment may reach (S7, T3.6): the allowlist Fogón computed for the run
    /// (provider API, git hosts, registries, `http` MCP servers) plus the agent's additions,
    /// sorted. A launcher that enforces egress applies exactly these and no others; the others
    /// ignore it.
    pub egress: Vec<String>,
}

/// A host the egress policy refused while a run was going on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedHost {
    /// The host that was refused.
    pub host: String,
    /// Why (`No matching allow rule (default deny)`, `Denied by local rule`).
    pub reason: String,
    /// How many requests were refused since the last time it was read.
    pub count: u64,
}

/// Whether a launcher can hold an agent to its egress allowlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    /// Egress is denied by default and only the allowlist is let through (the `sbx` pair sandbox).
    Enforced,
    /// The environment isolates files and processes but cannot enforce egress (`docker` until it
    /// gets an egress proxy; `host`, which isolates nothing): shown as "reduced isolation".
    Reduced,
}

impl Isolation {
    /// The label people see.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Enforced => "egress enforced",
            Self::Reduced => "reduced isolation",
        }
    }
}

/// The install command of one `stdio` MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpInstall {
    /// The server it installs, for the error that names it.
    pub server: String,
    /// The shell command.
    pub command: String,
}

/// What a launcher does with the `stdio` MCP servers of an agent (S7): they are commands the
/// agent's process starts, so they only run where the agent is isolated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum McpStdio {
    /// None: the agent runs on the host with no sandbox, and a declared command would run there.
    #[default]
    Refused,
    /// They run in the environment of the run (a container per run), but nothing installs them:
    /// the command must already be in the image.
    Run,
    /// They run in the pair's sandbox, and `install` commands run once when it is made.
    RunAndInstall,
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

    /// What this launcher does with `stdio` MCP servers; the default refuses them.
    fn mcp_stdio(&self) -> McpStdio {
        McpStdio::Refused
    }

    /// Whether this launcher enforces the egress allowlist of [`RunOwner::egress`]; the default
    /// cannot ([`Isolation::Reduced`]).
    fn isolation(&self) -> Isolation {
        Isolation::Reduced
    }

    /// A standing warning about this launcher's egress guarantee, for the log of every run: the
    /// machine it runs on does not back the allowlist (S7, T3.6). None: nothing to warn about.
    fn egress_warning(&self) -> Option<String> {
        None
    }

    /// The hosts the environment of `owner` refused since the last call (each is reported once
    /// until it is refused again). Best effort: what cannot be read is an empty list, because a
    /// log that cannot be read must not fail a run that has ended.
    async fn blocked_hosts(&self, owner: &RunOwner) -> Vec<BlockedHost> {
        let _ = owner;
        Vec::new()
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
