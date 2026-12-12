//! Doubles of the runtime's ports, for the tests of every crate that drives or implements them
//! (enable the `testing` feature of `fogon-core`). They never wait: a test runs them with
//! [`block_on`](crate::work::testing::block_on).

#![allow(clippy::unwrap_used, clippy::expect_used)] // doubles for tests

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::{
    BlockedHost, Canceller, Decoded, DriverError, Invocation, LaunchError, Launcher, McpStdio,
    Process, ProcessExit, ProviderDriver, RunOwner, StreamDecoder, StreamEnd, Turn, Workspace,
    WorkspaceError,
};
use crate::work::domain::{AgentName, ConversationId, EventKind, RunUsage, TicketKey};

/// What one scripted process does: prints its lines, then exits with `exit`.
#[derive(Debug, Clone)]
pub struct Script {
    /// The stdout lines.
    pub lines: Vec<String>,
    /// The exit code when nobody stops it.
    pub exit: i32,
    /// What it wrote on stderr.
    pub stderr: String,
}

impl Script {
    /// A process that prints `lines` and exits 0.
    #[must_use]
    pub fn ok(lines: &[&str]) -> Self {
        Self {
            lines: lines.iter().map(|&line| line.to_owned()).collect(),
            exit: 0,
            stderr: String::new(),
        }
    }
}

/// A [`Launcher`] that plays one [`Script`] per launch, in order, and remembers what it was given
/// and how it was stopped.
#[derive(Default)]
pub struct ScriptedLauncher {
    scripts: Mutex<VecDeque<Script>>,
    launched: Mutex<Vec<Invocation>>,
    terminations: Arc<Mutex<Vec<Duration>>>,
    owners: Mutex<Vec<RunOwner>>,
    mcp_stdio: McpStdio,
    blocked: Mutex<VecDeque<Vec<BlockedHost>>>,
    warning: Mutex<Option<String>>,
}

impl ScriptedLauncher {
    /// A launcher with these scripts for its next launches.
    #[must_use]
    pub fn new(scripts: Vec<Script>) -> Self {
        Self {
            scripts: Mutex::new(scripts.into()),
            mcp_stdio: McpStdio::RunAndInstall,
            ..Self::default()
        }
    }

    /// The same launcher saying it does this with `stdio` MCP servers.
    #[must_use]
    pub fn with_mcp_stdio(mut self, mcp_stdio: McpStdio) -> Self {
        self.mcp_stdio = mcp_stdio;
        self
    }

    /// The hosts its egress policy refuses, one list per call of `blocked_hosts` (a launcher
    /// that reports each refusal once: later calls find the list empty).
    ///
    /// # Panics
    /// Never, short of a poisoned lock.
    #[must_use]
    pub fn with_blocked(self, reads: Vec<Vec<BlockedHost>>) -> Self {
        *self.blocked.lock().unwrap() = reads.into();
        self
    }

    /// The warning its `egress_warning` gives.
    ///
    /// # Panics
    /// Never, short of a poisoned lock.
    #[must_use]
    pub fn with_warning(self, warning: &str) -> Self {
        *self.warning.lock().unwrap() = Some(warning.to_owned());
        self
    }

    /// Every invocation launched, in order.
    ///
    /// # Panics
    /// Never, short of a poisoned lock.
    #[must_use]
    pub fn launched(&self) -> Vec<Invocation> {
        self.launched.lock().unwrap().clone()
    }

    /// The owner of every run launched, in order.
    ///
    /// # Panics
    /// Never, short of a poisoned lock.
    #[must_use]
    pub fn owners(&self) -> Vec<RunOwner> {
        self.owners.lock().unwrap().clone()
    }

    /// The grace of every stop asked, in order.
    ///
    /// # Panics
    /// Never, short of a poisoned lock.
    #[must_use]
    pub fn terminations(&self) -> Vec<Duration> {
        self.terminations.lock().unwrap().clone()
    }
}

#[async_trait]
impl Launcher for ScriptedLauncher {
    fn mcp_stdio(&self) -> McpStdio {
        self.mcp_stdio
    }

    fn egress_warning(&self) -> Option<String> {
        self.warning.lock().unwrap().clone()
    }

    async fn blocked_hosts(&self, _owner: &RunOwner) -> Vec<BlockedHost> {
        self.blocked.lock().unwrap().pop_front().unwrap_or_default()
    }

    async fn launch_for(
        &self,
        invocation: &Invocation,
        owner: &RunOwner,
    ) -> Result<Box<dyn Process>, LaunchError> {
        self.owners.lock().unwrap().push(owner.clone());
        self.launch(invocation).await
    }

    async fn launch(&self, invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError> {
        self.launched.lock().unwrap().push(invocation.clone());
        let script = self
            .scripts
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| LaunchError("no script left".to_owned()))?;
        let stopped = Arc::new(AtomicBool::new(false));
        Ok(Box::new(ScriptedProcess {
            lines: script.lines.into(),
            exit: script.exit,
            stderr: script.stderr,
            canceller: Arc::new(ScriptedCanceller {
                stopped: stopped.clone(),
                terminations: self.terminations.clone(),
            }),
            stopped,
        }))
    }
}

struct ScriptedProcess {
    lines: VecDeque<String>,
    exit: i32,
    stderr: String,
    canceller: Arc<ScriptedCanceller>,
    stopped: Arc<AtomicBool>,
}

#[async_trait]
impl Process for ScriptedProcess {
    async fn next_line(&mut self) -> Option<String> {
        if self.stopped.load(Ordering::SeqCst) {
            return None;
        }
        self.lines.pop_front()
    }

    async fn wait(&mut self) -> ProcessExit {
        if self.stopped.load(Ordering::SeqCst) {
            ProcessExit {
                code: None,
                stderr_tail: String::new(),
            }
        } else {
            ProcessExit {
                code: Some(self.exit),
                stderr_tail: self.stderr.clone(),
            }
        }
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.canceller.clone()
    }
}

struct ScriptedCanceller {
    stopped: Arc<AtomicBool>,
    terminations: Arc<Mutex<Vec<Duration>>>,
}

#[async_trait]
impl Canceller for ScriptedCanceller {
    async fn terminate(&self, grace: Duration) {
        self.terminations.lock().unwrap().push(grace);
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// A driver for a made-up provider whose output lines are `session:ID`, `text:...`, `usage:N`,
/// `error:...` and `resume_missing`; its invocation is `stub-agent [--resume ID]` with the
/// thread on stdin.
pub struct StubDriver;

#[allow(clippy::unnecessary_literal_bound)] // the trait's signature
impl ProviderDriver for StubDriver {
    fn provider(&self) -> &str {
        "claude-code"
    }

    fn capabilities(&self) -> crate::work::runtime::Capabilities {
        crate::work::runtime::Capabilities::ALL
    }

    fn egress_hosts(&self) -> Vec<String> {
        vec!["api.stub.test".to_owned()]
    }

    fn invocation(&self, turn: &Turn<'_>) -> Result<Invocation, DriverError> {
        let mut args = Vec::new();
        if let Some(id) = turn.resume {
            args.push("--resume".to_owned());
            args.push(id.to_owned());
        }
        let text: Vec<&str> = turn.task.messages.iter().map(|m| m.text.as_str()).collect();
        Ok(Invocation {
            program: "stub-agent".to_owned(),
            args,
            env: [("FOGON_RUN_ID".to_owned(), turn.task.run.id.to_string())].into(),
            cwd: turn.workdir.to_owned(),
            stdin: Some(text.join("\n")),
            files: Vec::new(),
        })
    }

    fn decoder(&self) -> Box<dyn StreamDecoder> {
        Box::new(StubDecoder::default())
    }
}

#[derive(Default)]
struct StubDecoder {
    session: Option<String>,
    tokens: u64,
    end: StreamEnd,
}

impl StreamDecoder for StubDecoder {
    fn feed(&mut self, line: &str) -> Vec<Decoded> {
        let (head, rest) = line.split_once(':').unwrap_or((line, ""));
        let event = |kind| {
            vec![Decoded {
                kind,
                payload: rest.to_owned(),
            }]
        };
        match head {
            "session" => {
                self.session = Some(rest.to_owned());
                event(EventKind::Session)
            }
            "text" => {
                self.end.text = Some(rest.to_owned());
                event(EventKind::Text)
            }
            "usage" => {
                self.tokens = rest.parse().unwrap_or(0);
                event(EventKind::Usage)
            }
            "error" => {
                self.end.error = Some(rest.to_owned());
                Vec::new()
            }
            "resume_missing" => {
                self.end.resume_missing = true;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn usage(&self) -> RunUsage {
        RunUsage {
            input_tokens: self.tokens,
            ..RunUsage::default()
        }
    }

    fn session(&self) -> Option<String> {
        self.session.clone()
    }

    fn end(&self) -> StreamEnd {
        self.end.clone()
    }
}

/// A [`Workspace`] that answers a fixed directory, or refuses.
pub struct StubWorkspace {
    /// The directory it answers.
    pub dir: PathBuf,
    /// A reason to refuse instead.
    pub refuse: Option<String>,
}

#[async_trait]
impl Workspace for StubWorkspace {
    async fn prepare(
        &self,
        _project: &str,
        _ticket: &TicketKey,
    ) -> Result<PathBuf, WorkspaceError> {
        match &self.refuse {
            Some(reason) => Err(WorkspaceError(reason.clone())),
            None => Ok(self.dir.clone()),
        }
    }

    async fn prepare_talk(
        &self,
        _project: &str,
        _agent: Option<&AgentName>,
        _conversation: &ConversationId,
    ) -> Result<PathBuf, WorkspaceError> {
        match &self.refuse {
            Some(reason) => Err(WorkspaceError(reason.clone())),
            None => Ok(self.dir.clone()),
        }
    }
}
