use std::path::Path;

use super::invocation::Invocation;
use crate::work::application::RunTask;
use crate::work::domain::{EventKind, RunId, RunUsage};

/// Why the driver cannot build an invocation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct DriverError(pub String);

/// How the agent reaches its tools: the gateway of the runtime and the secret of this run (D122).
/// The secret lives as long as the run and never appears in a `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct ToolAccess {
    /// The gateway's base URL, as the agent's machine reaches it.
    pub url: String,
    /// The run's random secret.
    pub secret: String,
}

impl std::fmt::Debug for ToolAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolAccess")
            .field("url", &self.url)
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// What the driver builds one turn from.
#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    /// The claimed run, with the ticket, the new messages and the prompt pack.
    pub task: &'a RunTask,
    /// The ticket's working directory.
    pub workdir: &'a Path,
    /// The provider session to resume; none starts a new one.
    pub resume: Option<&'a str>,
    /// Whether this is a fresh start after the session to resume turned out to be missing: the
    /// agent only has the ticket and the new messages, and the prompt says so.
    pub session_lost: bool,
    /// How the agent reaches its tools; none when the runtime has no gateway.
    pub access: Option<&'a ToolAccess>,
}

/// One event the decoder read out of a line: the runtime numbers and stamps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// What it tells.
    pub kind: EventKind,
    /// Its payload (cut by the event itself when it is too long).
    pub payload: String,
}

/// How the output ended, as far as the provider said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamEnd {
    /// The session to resume does not exist on this machine.
    pub resume_missing: bool,
    /// The provider reported an error as the turn's result.
    pub error: Option<String>,
    /// The agent's last message, which is the ticket's result when it delivered nothing.
    pub text: Option<String>,
}

/// Reads the output lines of one process, in order.
pub trait StreamDecoder: Send {
    /// What one line says (nothing for a line that is not an event).
    fn feed(&mut self, line: &str) -> Vec<Decoded>;

    /// The tokens counted so far.
    fn usage(&self) -> RunUsage;

    /// The provider session, once the stream told it.
    fn session(&self) -> Option<String>;

    /// How the stream ended.
    fn end(&self) -> StreamEnd;
}

/// Everything that knows one provider: how to ask it for a turn and how to read its answer.
pub trait ProviderDriver: Send + Sync {
    /// The provider's name (`claude-code`), as the profile and the claim name it.
    fn provider(&self) -> &str;

    /// The invocation of one turn: arguments, `FOGON_*` variables, settings, the prompt on stdin
    /// and `--resume` when the turn has a session.
    ///
    /// # Errors
    /// [`DriverError`] when the turn cannot be asked for.
    fn invocation(&self, turn: &Turn<'_>) -> Result<Invocation, DriverError>;

    /// The run is over (or never started): the driver forgets what it kept for it, such as the
    /// private file of a run's tool configuration. Idempotent; the default keeps nothing.
    fn release(&self, _run: &RunId) {}

    /// A decoder for the output of one process.
    fn decoder(&self) -> Box<dyn StreamDecoder>;
}
