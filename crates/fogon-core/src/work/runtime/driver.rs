use std::collections::BTreeMap;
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

/// The decrypted secrets of a run (S6), for the one place that needs a value in a file: the
/// credentials of the agent's declared MCP servers (S7). Never in a `Debug`.
#[derive(Clone, Copy, Default)]
pub struct TurnSecrets<'a>(Option<&'a BTreeMap<String, String>>);

impl<'a> TurnSecrets<'a> {
    /// The secrets of a run, by name.
    #[must_use]
    pub fn new(values: &'a BTreeMap<String, String>) -> Self {
        Self(Some(values))
    }

    /// The value of the secret `name`, when the run holds it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.0?.get(name).map(String::as_str)
    }
}

impl std::fmt::Debug for TurnSecrets<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurnSecrets")
            .field("names", &self.0.map(|v| v.keys().collect::<Vec<_>>()))
            .finish_non_exhaustive() // the values are never shown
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
    /// The run's decrypted secrets, which an MCP server declared by the agent may name.
    pub secrets: TurnSecrets<'a>,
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

/// What a provider offers that Fogón's guardrails stand on (D147). A provider joins only with all
/// five: [`admit`] refuses the rest, and the conformance suite (`work::testing::driver_conformance`)
/// proves them through the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // five independent yes-or-no capabilities, not a state
pub struct Capabilities {
    /// A hook before every tool call that can block it (the guard, failing closed).
    pub blocking_pre_tool_hook: bool,
    /// A hook when the agent says it is done that can reject it (`before_done`).
    pub end_hook: bool,
    /// MCP servers configured per run.
    pub mcp_per_run: bool,
    /// Resuming a session.
    pub resume: bool,
    /// Structured events: tool calls and token usage.
    pub structured_events: bool,
}

impl Capabilities {
    /// Every capability.
    pub const ALL: Self = Self {
        blocking_pre_tool_hook: true,
        end_hook: true,
        mcp_per_run: true,
        resume: true,
        structured_events: true,
    };

    /// The names of the capabilities missing, in a fixed order.
    #[must_use]
    pub fn missing(self) -> Vec<&'static str> {
        [
            (
                self.blocking_pre_tool_hook,
                "a pre-tool hook that can block",
            ),
            (self.end_hook, "an end hook that can reject done"),
            (self.mcp_per_run, "MCP servers per run"),
            (self.resume, "session resume"),
            (self.structured_events, "structured events"),
        ]
        .into_iter()
        .filter_map(|(has, name)| (!has).then_some(name))
        .collect()
    }
}

/// Whether Fogón may run `driver`'s provider (D147): only with every [`Capabilities`].
///
/// # Errors
/// [`DriverError`] naming the provider and what it lacks.
pub fn admit(driver: &dyn ProviderDriver) -> Result<(), DriverError> {
    let missing = driver.capabilities().missing();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(DriverError(format!(
            "the provider {} cannot run in Fogón: it lacks {}",
            driver.provider(),
            missing.join(", ")
        )))
    }
}

/// Everything that knows one provider: how to ask it for a turn and how to read its answer.
pub trait ProviderDriver: Send + Sync {
    /// The provider's name (`claude-code`), as the profile and the claim name it.
    fn provider(&self) -> &str;

    /// What the provider offers that the guardrails stand on (D147).
    fn capabilities(&self) -> Capabilities;

    /// The invocation of one turn: arguments, `FOGON_*` variables, settings, the prompt on stdin
    /// and `--resume` when the turn has a session.
    ///
    /// # Errors
    /// [`DriverError`] when the turn cannot be asked for.
    fn invocation(&self, turn: &Turn<'_>) -> Result<Invocation, DriverError>;

    /// The hosts the provider's own process must reach (its API, its login), which the egress
    /// allowlist of every run includes (S7, T3.6). The default needs none.
    fn egress_hosts(&self) -> Vec<String> {
        Vec::new()
    }

    /// The run is over (or never started): the driver forgets what it kept for it, such as the
    /// private file of a run's tool configuration. Idempotent; the default keeps nothing.
    fn release(&self, _run: &RunId) {}

    /// A decoder for the output of one process.
    fn decoder(&self) -> Box<dyn StreamDecoder>;
}
