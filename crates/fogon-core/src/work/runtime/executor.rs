//! The runtime's use case: take a claimed run to its end (D117, D127).
//!
//! Core holds no loop and no timer: [`RunExecutor::begin`] prepares and launches, and the
//! [`ActiveRun`] it returns offers steps (`accept` a line, `flush` the batch, `apply_heartbeat`,
//! `check_limit`, `finish`). The host (tokio, in `fogon-app`) calls them on its own schedule:
//! every line, every second, every 15 s.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::driver::{ProviderDriver, StreamDecoder, StreamEnd, ToolAccess, Turn, TurnSecrets};
use super::invocation::Invocation;
use super::launcher::{Canceller, Launcher, McpInstall, McpStdio, Process, ProcessExit, RunOwner};
use super::link::RuntimeLink;
use super::secrets::{self, HeldSecrets, InFlightSecrets, RunSecrets, SecretOpener};
use super::workspace::Workspace;
use crate::work::application::{Clock, Completion, HeartbeatReply, RunTask, WorkError};
use crate::work::domain::{
    AgentName, DomainError, EgressInputs, EventKind, MAX_BATCH_EVENTS, McpTransport, Run, RunEvent,
    RunId, TicketResult, egress_allowlist,
};

/// Failed flushes of one call that the orchestrator answers with a gap before giving up.
const MAX_GAP_RETRIES: u32 = 3;
/// The cap of the summary a run leaves on the ticket when the agent delivered nothing.
const MAX_SUMMARY_BYTES: usize = 4_000;
/// The cap of a failure's text.
const MAX_FAILURE_TEXT: usize = 300;
/// The most output of a `before_start` script kept while it runs, in bytes.
const MAX_SCRIPT_OUTPUT: usize = 16_000;

/// The runtime's tunables; the defaults are the design's numbers.
#[derive(Debug, Clone)]
pub struct ExecutorConfig {
    /// A batch goes out after this long, in milliseconds (1 s).
    pub batch_interval_ms: i64,
    /// A batch goes out at this many events (64).
    pub batch_events: usize,
    /// How long SIGTERM has before SIGKILL (10 s).
    pub cancel_grace: Duration,
    /// The runtime stops a run at this percent of its minutes (120).
    pub limit_percent: u32,
    /// Events kept while the orchestrator does not answer; past it the run stops.
    pub max_buffered: usize,
}

impl Default for ExecutorConfig {
    fn default() -> Self {
        Self {
            batch_interval_ms: 1_000,
            batch_events: 64,
            cancel_grace: Duration::from_secs(10),
            limit_percent: 120,
            max_buffered: 10_000,
        }
    }
}

/// What the executor works with.
#[derive(Clone)]
pub struct ExecutorPorts {
    /// The connection to the control plane.
    pub link: Arc<dyn RuntimeLink>,
    /// Where processes run.
    pub launcher: Arc<dyn Launcher>,
    /// The provider's driver.
    pub driver: Arc<dyn ProviderDriver>,
    /// The ticket's working directory.
    pub workspace: Arc<dyn Workspace>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// The runtime's tool gateway; none when the agent has no tools.
    pub gateway: Option<Arc<dyn ToolGateway>>,
}

/// The runtime's gateway for the agent's tools (D122): it gives each run a secret and forgets it
/// when the run ends.
pub trait ToolGateway: Send + Sync {
    /// Opens the run's access: the gateway starts accepting its secret.
    fn open(&self, run: &RunId) -> ToolAccess;

    /// Closes it: the secret stops working at once.
    fn revoke(&self, run: &RunId);

    /// The run carries `before_done` scripts (S8): the gateway refuses its delivery until the
    /// scripts pass, and reports what they said through [`ToolGateway::before_done`]. A gateway
    /// that cannot do it leaves the default, and the executor refuses such a run.
    fn require_before_done(&self, run: &RunId) {
        let _ = run;
    }

    /// What the `before_done` scripts of the run said last (see [`DoneState`]).
    fn before_done(&self, run: &RunId) -> DoneState {
        let _ = run;
        DoneState::NotRequired
    }
}

/// The last verdict of the `before_done` scripts of a run, as the agent's `Stop` hook reported it
/// to the gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoneState {
    /// The run has no `before_done` scripts, or the gateway does not track them.
    NotRequired,
    /// The scripts are required and no hook has reported yet.
    Pending,
    /// The last run of the scripts passed.
    Passed,
    /// The last run failed (or the hook gave up): what the scripts printed, bounded.
    Failed(String),
}

/// Why the steps before the agent starts must stop (see [`StartGuard`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartInterrupt {
    /// The time the steps were given is over.
    TimedOut,
    /// A person cancelled the run.
    Cancelled,
    /// The run is not ours any more, or the runtime is going down.
    LeaseLost,
}

/// Watches the steps before the agent starts (the `before_start` scripts), which run before an
/// [`ActiveRun`] exists and so have no host loop of their own. Core holds no timer: the host
/// implements this with its clock, the cancel and lost-lease news of the heartbeat and its
/// shutdown. The lease itself is renewed by the host's heartbeat, which covers every run held.
#[async_trait::async_trait]
pub trait StartGuard: Send {
    /// Resolves when the steps must stop: `within` passed, the run was cancelled or lost, or the
    /// runtime is stopping. It stays pending otherwise.
    async fn interrupted(&mut self, within: Duration) -> StartInterrupt;
}

/// A guard that never interrupts: for hosts and tests that bound nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unwatched;

#[async_trait::async_trait]
impl StartGuard for Unwatched {
    async fn interrupted(&mut self, _within: Duration) -> StartInterrupt {
        std::future::pending().await
    }
}

/// The most the `before_start` scripts of a run may take in all, in minutes (or the run's own
/// minutes when fewer).
pub const MAX_BEFORE_START_MINUTES: u32 = 15;

/// Why the steps before the agent ended the run's start.
enum Halt {
    /// Close the run failed with this code and text.
    Failed(&'static str, String),
    /// Close it cancelled.
    Cancelled,
    /// Report nothing: the run is not ours.
    LeaseLost,
}

enum Raced<T> {
    Done(T),
    Stop(StartInterrupt),
}

/// Reads a script's output and its end, stopping at the first interruption of `guard`. The
/// output is bounded (its end is kept).
async fn watch_script(
    process: &mut dyn Process,
    guard: &mut dyn StartGuard,
    remaining: &(dyn Fn() -> Duration + Sync),
) -> (String, Result<ProcessExit, StartInterrupt>) {
    let mut output = String::new();
    loop {
        match raced(process.next_line(), guard, remaining()).await {
            Raced::Done(Some(line)) => {
                output.push_str(&line);
                output.push('\n');
                if output.len() > MAX_SCRIPT_OUTPUT {
                    output = tail(&output, MAX_SCRIPT_OUTPUT / 2);
                }
            }
            Raced::Done(None) => break,
            Raced::Stop(why) => return (output, Err(why)),
        }
    }
    match raced(process.wait(), guard, remaining()).await {
        Raced::Done(exit) => (output, Ok(exit)),
        Raced::Stop(why) => (output, Err(why)),
    }
}

/// The output of `work` unless `guard` interrupts first (`work` is polled first).
async fn raced<T>(
    work: impl std::future::Future<Output = T>,
    guard: &mut dyn StartGuard,
    within: Duration,
) -> Raced<T> {
    let mut work = std::pin::pin!(work);
    let mut stop = std::pin::pin!(guard.interrupted(within));
    std::future::poll_fn(|cx| {
        if let std::task::Poll::Ready(value) = work.as_mut().poll(cx) {
            return std::task::Poll::Ready(Raced::Done(value));
        }
        stop.as_mut().poll(cx).map(Raced::Stop)
    })
    .await
}

/// The access of a run, revoked (and the driver's private files with it) when it drops (the run ended, failed to start, or was abandoned).
struct Access {
    gateway: Arc<dyn ToolGateway>,
    driver: Arc<dyn ProviderDriver>,
    run: RunId,
    grant: ToolAccess,
}

impl Drop for Access {
    fn drop(&mut self) {
        self.gateway.revoke(&self.run);
        self.driver.release(&self.run);
    }
}

/// Why the runtime stops a run that is still going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// A person asked for it.
    Cancelled,
    /// It passed its minutes.
    Limit,
    /// It passed its tokens (D103).
    TokenLimit,
    /// A conversation's turn passed what was left of the conversation's token budget (T5.3).
    BudgetExhausted,
    /// The orchestrator was unreachable for so long that the events no longer fit.
    EventsLost,
}

/// What a step tells the host to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Keep going.
    Continue,
    /// Stop the agent, then [`ActiveRun::finish`].
    Stop(StopReason),
    /// The run is not ours any more: kill the agent and drop the run; nothing can be reported.
    LeaseLost,
}

/// What [`ActiveRun::abort`] hands the host: the stop to run while it keeps reading lines.
pub struct Abort {
    canceller: Arc<dyn Canceller>,
    grace: Duration,
}

impl Abort {
    /// SIGTERM, then SIGKILL after the grace (at once for a lost lease).
    pub async fn run(self) {
        self.canceller.terminate(self.grace).await;
    }
}

/// How [`RunExecutor::begin`] went.
pub enum Begun {
    /// The agent is running.
    Running(Box<ActiveRun>),
    /// It never ran: the run was closed as failed.
    Ended(Box<Run>),
}

/// How [`ActiveRun::finish`] went.
#[derive(Debug)]
pub enum Finish {
    /// The session to resume was missing: a fresh agent runs now; keep reading lines.
    Relaunched,
    /// The run is closed.
    Completed(Box<Run>),
    /// The lease was lost: nothing was reported.
    LeaseLost,
}

/// The runtime use case: claimed run in, closed run out.
#[derive(Clone)]
pub struct RunExecutor {
    ports: ExecutorPorts,
    config: ExecutorConfig,
    secrets: Option<Arc<dyn SecretOpener>>,
    in_flight: InFlightSecrets,
}

impl RunExecutor {
    /// An executor over its ports.
    #[must_use]
    pub fn new(ports: ExecutorPorts, config: ExecutorConfig) -> Self {
        Self {
            ports,
            config,
            secrets: None,
            in_flight: InFlightSecrets::default(),
        }
    }

    /// Holds the secrets of each run in `in_flight` while it runs, for the [`super::RedactingLink`]
    /// the tool gateway calls through.
    #[must_use]
    pub fn with_in_flight(mut self, in_flight: InFlightSecrets) -> Self {
        self.in_flight = in_flight;
        self
    }

    /// Decrypts the secrets of every run with `opener` (the runtime's own key, S6). Without one a
    /// run that has secrets fails before anything starts, naming them.
    #[must_use]
    pub fn with_secrets(mut self, opener: Option<Arc<dyn SecretOpener>>) -> Self {
        self.secrets = opener;
        self
    }

    /// Prepares the workspace, asks the driver for the invocation, launches it and tells the
    /// control plane the agent started (the run goes to `running`). A step before the launch that
    /// fails closes the run as failed instead.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] when the run is not ours; [`WorkError`] when the control plane
    /// cannot be reached.
    pub async fn begin(&self, task: RunTask) -> Result<Begun, WorkError> {
        self.begin_watched(task, &mut Unwatched).await
    }

    /// Like [`RunExecutor::begin`], with the `before_start` scripts watched by `guard`: they
    /// stop at the budget (the run's minutes, at most [`MAX_BEFORE_START_MINUTES`]), a cancel or
    /// a lost lease. A timeout fails the run `before_start_failed`; a cancel closes it cancelled.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] when the run is not ours or was lost meanwhile; [`WorkError`]
    /// when the control plane cannot be reached.
    #[allow(clippy::too_many_lines)] // the begin of a run, step by step
    pub async fn begin_watched(
        &self,
        task: RunTask,
        guard: &mut dyn StartGuard,
    ) -> Result<Begun, WorkError> {
        let run = task.run.id.clone();
        if let Some(text) = self.provider_mismatch(&task) {
            return self.fail(&run, "provider_mismatch", &text).await;
        }
        // Before anything is prepared or started: a secret this runtime cannot read ends the run.
        let secrets =
            match secrets::load(self.ports.link.as_ref(), self.secrets.as_deref(), &task).await {
                Ok(secrets) => secrets,
                Err((code, text)) => return self.fail(&run, code, &text).await,
            };
        // The MCP servers the agent declared (S7): their secrets and where their commands run.
        if let Err((code, text)) = check_mcp(&task, &secrets, self.ports.launcher.mcp_stdio()) {
            return self.fail(&run, code, &secrets.scrub(&text)).await;
        }
        // While the run lives, what its agent sends through the tool gateway is redacted too.
        let held = self.in_flight.hold(&run, &secrets);
        let prepared = match &task.run.conversation {
            Some(conversation) => {
                self.ports
                    .workspace
                    .prepare_talk(&task.project.name, task.agent.as_ref(), conversation)
                    .await
            }
            None => {
                self.ports
                    .workspace
                    .prepare_for(&task.project.name, task.agent.as_ref(), &task.ticket.key)
                    .await
            }
        };
        let workdir = match prepared {
            Ok(dir) => dir,
            Err(error) => {
                return self
                    .fail(&run, "workspace_failed", &error.to_string())
                    .await;
            }
        };
        let resume = task.session.clone();
        let access = self.ports.gateway.as_ref().map(|gateway| Access {
            gateway: gateway.clone(),
            driver: self.ports.driver.clone(),
            run: run.clone(),
            grant: gateway.open(&run),
        });
        if let Err(halt) = self
            .apply_guardrails(&task, &workdir, access.as_ref(), guard)
            .await
        {
            return self.halted(&run, halt).await;
        }
        let process = match self
            .spawn(
                &task,
                &workdir,
                (resume.as_deref(), false),
                access.as_ref(),
                &secrets,
            )
            .await
        {
            Ok(process) => process,
            Err((code, text)) => return self.fail(&run, code, &secrets.scrub(&text)).await,
        };
        let canceller = process.canceller();
        if let Err(error) = self.ports.link.start(&run).await {
            canceller.terminate(Duration::ZERO).await;
            // A run the control plane still holds for us must not stay claimed until its lease
            // expires: close it failed. A lost lease has nothing to close, and a control plane
            // that cannot be reached leaves the lease to expire.
            if !matches!(error, WorkError::LeaseLost { .. }) {
                let failed =
                    Completion::failed("start_failed", &cut(&error.to_string(), MAX_FAILURE_TEXT));
                if let Ok(closed) = self.ports.link.complete(&run, failed).await {
                    return Ok(Begun::Ended(Box::new(closed)));
                }
            }
            return Err(error);
        }
        Ok(Begun::Running(Box::new(ActiveRun {
            started_ms: self.ports.clock.now_ms(),
            resumed: resume.is_some(),
            decoder: self.ports.driver.decoder(),
            ports: self.ports.clone(),
            config: self.config.clone(),
            task,
            workdir,
            process,
            canceller,
            next_seq: 1,
            buffer: VecDeque::new(),
            stop: None,
            lost: false,
            fell_back: false,
            exit: None,
            access,
            secrets,
            _held: held,
        })))
    }

    /// Why this runtime cannot drive `task`'s provider, if it cannot.
    fn provider_mismatch(&self, task: &RunTask) -> Option<String> {
        (task.run.requirements.provider != self.ports.driver.provider()).then(|| {
            format!(
                "this runtime drives {}, the run asks for {}",
                self.ports.driver.provider(),
                task.run.requirements.provider
            )
        })
    }

    /// The scripts of the run's guardrails before the agent starts: tells the gateway the run
    /// needs its `before_done` to pass, then runs `before_start`.
    async fn apply_guardrails(
        &self,
        task: &RunTask,
        workdir: &std::path::Path,
        access: Option<&Access>,
        guard: &mut dyn StartGuard,
    ) -> Result<(), Halt> {
        if !task.guardrails.before_done.is_empty() {
            let Some(held) = access else {
                return Err(Halt::Failed(
                    "before_done_failed",
                    "the run has before_done scripts and the runtime has no gateway to see them pass"
                        .to_owned(),
                ));
            };
            held.gateway.require_before_done(&task.run.id);
        }
        self.run_before_start(task, workdir, access, guard).await
    }

    /// Runs the `before_start` scripts of the run's guardrails, one after another, through the
    /// launcher: inside the same isolation as the agent (the run's sandbox or container), in the
    /// run's working directory. The first that fails ends the step with a message that names it,
    /// its exit code and the end of its output. Nothing of the repository or the agent decides
    /// what runs: only the platform's guardrails.
    async fn run_before_start(
        &self,
        task: &RunTask,
        workdir: &std::path::Path,
        access: Option<&Access>,
        guard: &mut dyn StartGuard,
    ) -> Result<(), Halt> {
        let owner = owner_of(&self.ports, task, workdir);
        let budget_minutes = task.run.max_minutes.min(MAX_BEFORE_START_MINUTES);
        let budget_ms = i64::from(budget_minutes) * 60_000;
        let began_ms = self.ports.clock.now_ms();
        let remaining = || {
            let left = budget_ms - (self.ports.clock.now_ms() - began_ms);
            Duration::from_millis(left.max(0).unsigned_abs())
        };
        for script in &task.guardrails.before_start {
            let invocation = Invocation {
                program: "sh".to_owned(),
                // Standard error joins standard output, so the output is one stream.
                args: vec!["-c".to_owned(), format!("exec 2>&1; {}", script.as_str())],
                env: BTreeMap::from([
                    ("FOGON_RUN_ID".to_owned(), task.run.id.to_string()),
                    ("FOGON_TICKET".to_owned(), task.ticket.key.to_string()),
                    ("FOGON_PROJECT".to_owned(), task.project.name.clone()),
                ]),
                cwd: workdir.to_owned(),
                stdin: None,
                files: Vec::new(),
            };
            let secret = access.map_or("", |held| held.grant.secret.as_str());
            let say = |what: &str, output: &str| {
                let head = format!("before_start `{}` {what}: ", cut(script.as_str(), 60));
                let room = MAX_FAILURE_TEXT.saturating_sub(head.len()).max(40);
                Halt::Failed(
                    "before_start_failed",
                    format!("{head}{}", tail(&redact(output.trim(), secret), room)),
                )
            };
            let mut process = self
                .ports
                .launcher
                .launch_for(&invocation, &owner)
                .await
                .map_err(|error| say("failed (not launched)", &error.to_string()))?;
            let (mut output, ended) = watch_script(process.as_mut(), guard, &remaining).await;
            match ended {
                Err(why) => {
                    // The script is stopped for good: its whole group, no grace.
                    process.canceller().terminate(Duration::ZERO).await;
                    let _ = process.wait().await;
                    return Err(match why {
                        StartInterrupt::TimedOut => say(
                            &format!("timed out after {budget_minutes} minutes"),
                            &output,
                        ),
                        StartInterrupt::Cancelled => Halt::Cancelled,
                        StartInterrupt::LeaseLost => Halt::LeaseLost,
                    });
                }
                Ok(exit) if !exit.success() => {
                    if output.trim().is_empty() {
                        output.clone_from(&exit.stderr_tail);
                    }
                    let what = exit.code.map_or_else(
                        || "failed (ended by a signal)".to_owned(),
                        |code| format!("failed (exit {code})"),
                    );
                    return Err(say(&what, &output));
                }
                Ok(_) => {}
            }
        }
        Ok(())
    }

    /// Closes the run for what stopped its start.
    async fn halted(&self, run: &RunId, halt: Halt) -> Result<Begun, WorkError> {
        match halt {
            Halt::Failed(code, text) => self.fail(run, code, &text).await,
            Halt::Cancelled => {
                let closed = self
                    .ports
                    .link
                    .complete(run, Completion::cancelled())
                    .await?;
                Ok(Begun::Ended(Box::new(closed)))
            }
            Halt::LeaseLost => Err(WorkError::LeaseLost {
                run: run.to_string(),
            }),
        }
    }

    async fn fail(&self, run: &RunId, code: &str, text: &str) -> Result<Begun, WorkError> {
        let closed = self
            .ports
            .link
            .complete(run, Completion::failed(code, &cut(text, MAX_FAILURE_TEXT)))
            .await?;
        Ok(Begun::Ended(Box::new(closed)))
    }

    #[allow(clippy::too_many_arguments)] // the run's inputs, each a different kind
    async fn spawn(
        &self,
        task: &RunTask,
        workdir: &std::path::Path,
        resume: (Option<&str>, bool),
        access: Option<&Access>,
        secrets: &RunSecrets,
    ) -> Result<Box<dyn Process>, (&'static str, String)> {
        spawn(&self.ports, task, workdir, resume, access, secrets).await
    }
}

/// Whether the run can start the MCP servers its agent declared: each secret they name is held
/// by the run (naming the one that is not), and the launcher runs `stdio` commands only where the
/// agent is isolated and installs them only where there is a sandbox that lives past one run.
fn check_mcp(
    task: &RunTask,
    secrets: &RunSecrets,
    launcher: McpStdio,
) -> Result<(), (&'static str, String)> {
    for server in &task.mcp_servers {
        if let Some(missing) = server
            .secrets
            .iter()
            .find(|name| !secrets.env.contains_key(name.as_str()))
        {
            return Err((
                "secret_missing",
                format!(
                    "the MCP server {} needs the secret {missing}, which this agent and project do not have: set it with `fogon secret set {missing}`",
                    server.name
                ),
            ));
        }
        if let McpTransport::Stdio { install, .. } = &server.transport {
            match (launcher, install) {
                (McpStdio::Refused, _) => {
                    return Err((
                        "mcp_stdio_unsupported",
                        format!(
                            "the MCP server {} is a stdio command, which only runs inside a sandbox or a container, and this runtime's launcher has none: use the sbx launcher, or declare an http server",
                            server.name
                        ),
                    ));
                }
                (McpStdio::Run, Some(_)) => {
                    return Err((
                        "mcp_install_unsupported",
                        format!(
                            "the MCP server {} has an install command, which only runs when a sandbox is created, and this launcher makes a container per run: put the server in the sandbox image instead",
                            server.name
                        ),
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The hosts the run's environment may reach: the provider's, the project's git hosts, the
/// registries of the stack found in `workdir`, the agent's `http` MCP servers and the agent's
/// own additions (S7, T3.6).
fn egress_of(ports: &ExecutorPorts, task: &RunTask, workdir: &std::path::Path) -> Vec<String> {
    let provider_hosts = ports.driver.egress_hosts();
    let repo_urls: Vec<String> = task
        .project
        .repos
        .iter()
        .map(|repo| repo.url.clone())
        .collect();
    let stack_files = ports.workspace.stack_files(workdir);
    egress_allowlist(&EgressInputs {
        provider_hosts: &provider_hosts,
        repo_urls: &repo_urls,
        stack_files: &stack_files,
        mcp_servers: &task.mcp_servers,
        additions: &task.guardrails.network.allow,
    })
}

fn owner_of(ports: &ExecutorPorts, task: &RunTask, workdir: &std::path::Path) -> RunOwner {
    RunOwner {
        egress: egress_of(ports, task, workdir),
        workspace: task.project.workspace.to_string(),
        agent: task.agent.as_ref().map_or_else(
            || AgentName::derived_from(&task.project.name, |_| false).to_string(),
            ToString::to_string,
        ),
        project: task.project.name.clone(),
        // The scripts of a run go through `run_before_start`, every run, inside the isolation: a
        // launcher's own one-time preparation (the sandbox pool's) has no source.
        before_start: None,
        image: task.sandbox_image.clone(),
        mcp_installs: task
            .mcp_servers
            .iter()
            .filter_map(|server| match &server.transport {
                McpTransport::Stdio {
                    install: Some(command),
                    ..
                } => Some(McpInstall {
                    server: server.name.clone(),
                    command: command.clone(),
                }),
                _ => None,
            })
            .collect(),
    }
}

/// The variable that lists the names of the secrets a run holds (names only).
const SECRET_NAMES_VAR: &str = "FOGON_SECRET_NAMES";

#[allow(clippy::too_many_arguments)] // the run's inputs, each a different kind
async fn spawn(
    ports: &ExecutorPorts,
    task: &RunTask,
    workdir: &std::path::Path,
    (resume, session_lost): (Option<&str>, bool),
    access: Option<&Access>,
    secrets: &RunSecrets,
) -> Result<Box<dyn Process>, (&'static str, String)> {
    let mut invocation = ports
        .driver
        .invocation(&Turn {
            task,
            workdir,
            resume,
            session_lost,
            access: access.map(|a| &a.grant),
            secrets: TurnSecrets::new(&secrets.env),
        })
        .map_err(|error| ("driver_failed", error.to_string()))?;
    // The secrets of the run travel in its environment (the launchers put that in a private env
    // file, never on a command line) and nowhere else: not the prompt, not the arguments.
    invocation
        .env
        .extend(secrets.env.iter().map(|(k, v)| (k.clone(), v.clone())));
    // Their names (never values) travel next to them, so `fogon check` inside the run knows which
    // values to look for in a diff (S6). A secret is never named `FOGON_*`: no collision.
    if !secrets.env.is_empty() {
        let names: Vec<&str> = secrets.env.keys().map(String::as_str).collect();
        invocation
            .env
            .insert(SECRET_NAMES_VAR.to_owned(), names.join(","));
    }
    let owner = owner_of(ports, task, workdir);
    ports
        .launcher
        .launch_for(&invocation, &owner)
        .await
        .map_err(|error| ("launch_failed", error.to_string()))
}

/// One run in progress: the agent process, the events not yet acknowledged and the clocks.
pub struct ActiveRun {
    ports: ExecutorPorts,
    config: ExecutorConfig,
    task: RunTask,
    workdir: PathBuf,
    process: Box<dyn Process>,
    decoder: Box<dyn StreamDecoder>,
    canceller: Arc<dyn Canceller>,
    next_seq: u64,
    buffer: VecDeque<RunEvent>,
    started_ms: i64,
    resumed: bool,
    fell_back: bool,
    stop: Option<StopReason>,
    lost: bool,
    exit: Option<ProcessExit>,
    /// Held for its `Drop`: the gateway forgets the run's secret with it.
    access: Option<Access>,
    /// The run's decrypted secrets: redacted from everything the run reports.
    secrets: RunSecrets,
    /// Its hold on them for the tool gateway's link, released when the run ends.
    _held: HeldSecrets,
}

impl ActiveRun {
    /// The run.
    #[must_use]
    pub fn run_id(&self) -> &RunId {
        &self.task.run.id
    }

    /// The next line of the agent's output; `None` when it closed it.
    pub async fn next_line(&mut self) -> Option<String> {
        self.process.next_line().await
    }

    /// `text` without the run's secret: the agent's tool server holds it (and a sandbox's command
    /// line may), so whatever comes back can too, and nothing of it may leave the runtime.
    fn scrub(&self, text: &str) -> String {
        let text = match &self.access {
            Some(access) if !access.grant.secret.is_empty() => {
                text.replace(&access.grant.secret, "[redacted]")
            }
            _ => text.to_owned(),
        };
        // The run's own secrets (S6): each value becomes `[redacted:<name>]`.
        self.secrets.scrub(&text)
    }

    /// Decodes one line into events and buffers them with the next seqs.
    pub fn accept(&mut self, line: &str) -> Signal {
        let at = self.ports.clock.now_ms();
        for decoded in self.decoder.feed(line) {
            self.buffer.push_back(RunEvent::new(
                self.task.run.id.clone(),
                self.next_seq,
                at,
                decoded.kind,
                &self.scrub(&decoded.payload),
            ));
            self.next_seq += 1;
        }
        if self.buffer.len() > self.config.max_buffered {
            Signal::Stop(StopReason::EventsLost)
        } else {
            Signal::Continue
        }
    }

    /// Whether the batch should go out: it holds 64 events, or its oldest is a second old.
    #[must_use]
    pub fn flush_due(&self) -> bool {
        let Some(oldest) = self.buffer.front() else {
            return false;
        };
        self.buffer.len() >= self.config.batch_events
            || self.ports.clock.now_ms() - oldest.at >= self.config.batch_interval_ms
    }

    /// Sends what is buffered, in order. A gap answer resends from the seq the orchestrator
    /// expects; an unreachable orchestrator keeps the events for the next call.
    ///
    /// # Errors
    /// [`WorkError`] when the control plane cannot be reached (nothing is lost) or answers a gap
    /// that the buffer cannot fill.
    pub async fn flush(&mut self) -> Result<Signal, WorkError> {
        let mut gaps = 0;
        let mut signal = Signal::Continue;
        while !self.buffer.is_empty() {
            let batch: Vec<RunEvent> = self.buffer.iter().take(MAX_BATCH_EVENTS).cloned().collect();
            match self.ports.link.events(&self.task.run.id, &batch).await {
                Ok(ack) => {
                    let before = self.buffer.len();
                    while self.buffer.front().is_some_and(|e| e.seq <= ack.acked_seq) {
                        self.buffer.pop_front();
                    }
                    if self.buffer.len() == before {
                        return Err(WorkError::Unavailable(
                            "the control plane acknowledged no event".to_owned(),
                        ));
                    }
                    if ack.cancel {
                        signal = Signal::Stop(StopReason::Cancelled);
                    }
                }
                Err(WorkError::Domain(DomainError::SeqGap { expected_seq })) => {
                    gaps += 1;
                    while self.buffer.front().is_some_and(|e| e.seq < expected_seq) {
                        self.buffer.pop_front();
                    }
                    let hole = self.buffer.front().is_some_and(|e| e.seq != expected_seq);
                    if gaps > MAX_GAP_RETRIES || hole {
                        return Err(WorkError::Conflict(format!(
                            "the control plane expects seq {expected_seq}, which this runtime no longer has"
                        )));
                    }
                }
                Err(WorkError::LeaseLost { .. }) => return Ok(Signal::LeaseLost),
                Err(error) => return Err(error),
            }
        }
        Ok(signal)
    }

    /// What a heartbeat reply asks of this run.
    #[must_use]
    pub fn apply_heartbeat(&self, reply: &HeartbeatReply) -> Signal {
        if reply.lost.contains(&self.task.run.id) {
            Signal::LeaseLost
        } else if reply.cancel.contains(&self.task.run.id) {
            Signal::Stop(StopReason::Cancelled)
        } else {
            Signal::Continue
        }
    }

    /// Whether the run passed a limit: the profile's minutes or tokens plus the runtime's margin
    /// (120 %). Minutes win when both are over.
    #[must_use]
    pub fn check_limit(&self) -> Signal {
        let limit_ms =
            i64::from(self.task.run.max_minutes) * 60_000 * i64::from(self.config.limit_percent)
                / 100;
        if self.ports.clock.now_ms() - self.started_ms > limit_ms {
            return Signal::Stop(StopReason::Limit);
        }
        if let Some(left) = self.task.prompt.budget_tokens {
            // The budget counts what the person is billed for: input plus output, and it is a
            // ceiling, not a target, so there is no margin on it.
            let usage = self.decoder.usage();
            if usage.input_tokens.saturating_add(usage.output_tokens) > left {
                return Signal::Stop(StopReason::BudgetExhausted);
            }
        }
        if let Some(max) = self.task.prompt.max_tokens {
            let usage = self.decoder.usage();
            let used = usage
                .input_tokens
                .saturating_add(usage.output_tokens)
                .saturating_add(usage.cache_read_tokens)
                .saturating_add(usage.cache_creation_tokens);
            let limit = max.saturating_mul(u64::from(self.config.limit_percent)) / 100;
            if used > limit {
                return Signal::Stop(StopReason::TokenLimit);
            }
        }
        Signal::Continue
    }

    /// Records why the agent is being stopped and hands back the stop for the host to run while
    /// it keeps reading lines. `None` for [`Signal::Continue`].
    pub fn abort(&mut self, signal: Signal) -> Option<Abort> {
        let grace = match signal {
            Signal::Continue => return None,
            Signal::Stop(reason) => {
                self.stop.get_or_insert(reason);
                self.config.cancel_grace
            }
            Signal::LeaseLost => {
                self.lost = true;
                Duration::ZERO
            }
        };
        Some(Abort {
            canceller: self.canceller.clone(),
            grace,
        })
    }

    /// The agent's output closed: reads how it ended and closes the run (flushing what is left),
    /// or relaunches without `--resume` when the session to resume does not exist here. Safe to
    /// call again after an error.
    ///
    /// # Errors
    /// [`WorkError`] when the control plane cannot be reached; call again.
    pub async fn finish(&mut self) -> Result<Finish, WorkError> {
        let exit = if let Some(exit) = &self.exit {
            exit.clone()
        } else {
            let exit = self.process.wait().await;
            self.exit = Some(exit.clone());
            exit
        };
        let end = self.decoder.end();
        if self.lost {
            return Ok(Finish::LeaseLost);
        }
        if self.stop.is_none() && self.resumed && !self.fell_back && end.resume_missing {
            self.fell_back = true;
            self.resumed = false;
            return match spawn(
                &self.ports,
                &self.task,
                &self.workdir,
                (None, true),
                self.access.as_ref(),
                &self.secrets,
            )
            .await
            {
                Ok(process) => {
                    self.canceller = process.canceller();
                    self.process = process;
                    self.decoder = self.ports.driver.decoder();
                    self.exit = None;
                    Ok(Finish::Relaunched)
                }
                Err((code, text)) => {
                    let text = self.scrub(&text);
                    self.close(Completion::failed(code, &cut(&text, MAX_FAILURE_TEXT)))
                        .await
                }
            };
        }
        self.record_blocked_hosts().await;
        if self.flush().await? == Signal::LeaseLost {
            return Ok(Finish::LeaseLost);
        }
        let mut completion = self.completion_of(&exit, &end);
        completion.outcome.usage = self.decoder.usage();
        completion.outcome.session = self.decoder.session();
        self.close(completion).await
    }

    /// How the run ended, as the completion that closes it.
    fn completion_of(&self, exit: &ProcessExit, end: &StreamEnd) -> Completion {
        match self.stop {
            Some(StopReason::Cancelled) => Completion::cancelled(),
            Some(StopReason::Limit) => Completion::failed(
                "limit_exceeded",
                &format!(
                    "the run reached {}% of its {} minutes and was stopped",
                    self.config.limit_percent, self.task.run.max_minutes
                ),
            ),
            Some(StopReason::TokenLimit) => Completion::failed(
                "limit_exceeded",
                &format!(
                    "the run reached {}% of its {} tokens and was stopped",
                    self.config.limit_percent,
                    self.task.prompt.max_tokens.unwrap_or_default()
                ),
            ),
            Some(StopReason::BudgetExhausted) => Completion::failed(
                "budget_exhausted",
                &format!(
                    "the turn passed the {} tokens left of the conversation's budget and was stopped",
                    self.task.prompt.budget_tokens.unwrap_or_default()
                ),
            ),
            Some(StopReason::EventsLost) => Completion::failed(
                "events_lost",
                "the control plane did not answer for too long and the run's events no longer fit",
            ),
            None if exit.success() && end.error.is_none() => self.success(end.text.as_deref()),
            None => Completion::failed(
                "agent_failed",
                &self.scrub(&failure_text(exit, end.error.as_deref())),
            ),
        }
    }

    /// Adds an `egress_blocked` event for every host the launcher's egress policy refused during
    /// the run (S7, T3.6), so the run log shows what the agent could not reach. The launcher
    /// reports each refusal once, so a second call after an error adds nothing.
    async fn record_blocked_hosts(&mut self) {
        if let Some(warning) = self.ports.launcher.egress_warning() {
            self.buffer.push_back(RunEvent::new(
                self.task.run.id.clone(),
                self.next_seq,
                self.ports.clock.now_ms(),
                EventKind::Text,
                &format!("egress warning: {warning}"),
            ));
            self.next_seq += 1;
        }
        let owner = owner_of(&self.ports, &self.task, &self.workdir);
        for blocked in self.ports.launcher.blocked_hosts(&owner).await {
            let payload = format!(
                r#"{{"host":{},"reason":{},"count":{}}}"#,
                json_string(&blocked.host),
                json_string(&blocked.reason),
                blocked.count
            );
            self.buffer.push_back(RunEvent::new(
                self.task.run.id.clone(),
                self.next_seq,
                self.ports.clock.now_ms(),
                EventKind::EgressBlocked,
                &payload,
            ));
            self.next_seq += 1;
        }
    }

    /// How a clean end closes the run: succeeded with the agent's last text, unless its
    /// `before_done` scripts did not pass.
    fn success(&self, text: Option<&str>) -> Completion {
        if let Some(why) = self.before_done_failure() {
            return Completion::failed("before_done_failed", &why);
        }
        let mut done = Completion::succeeded();
        done.result = text.map(|text| TicketResult {
            summary: cut(&self.scrub(text), MAX_SUMMARY_BYTES),
            pull_requests: Vec::new(),
        });
        done
    }

    /// Why the run cannot succeed on its `before_done` scripts: none when it has none or the last
    /// run of them passed. Anything but a pass fails closed: a hook that never reported leaves
    /// the run without proof.
    fn before_done_failure(&self) -> Option<String> {
        if self.task.guardrails.before_done.is_empty() {
            return None;
        }
        let state = self.access.as_ref().map_or(DoneState::NotRequired, |held| {
            held.gateway.before_done(&self.task.run.id)
        });
        let head = "before_done did not pass: ";
        let room = MAX_FAILURE_TEXT - head.len();
        match state {
            DoneState::Passed => None,
            DoneState::Failed(output) => {
                Some(format!("{head}{}", tail(&self.scrub(output.trim()), room)))
            }
            DoneState::Pending | DoneState::NotRequired => Some(format!(
                "{head}the agent finished and its Stop hook never reported the scripts"
            )),
        }
    }

    async fn close(&mut self, completion: Completion) -> Result<Finish, WorkError> {
        // `&mut`: the future never shares the run (a process need not be `Sync`).
        let link = self.ports.link.clone();
        let run = self.task.run.id.clone();
        match link.complete(&run, completion).await {
            Ok(run) => Ok(Finish::Completed(Box::new(run))),
            Err(WorkError::LeaseLost { .. }) => Ok(Finish::LeaseLost),
            Err(error) => Err(error),
        }
    }
}

/// `text` as a JSON string literal.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn failure_text(exit: &ProcessExit, error: Option<&str>) -> String {
    let text = error
        .map(str::to_owned)
        .filter(|text| !text.trim().is_empty())
        .or_else(|| Some(exit.stderr_tail.trim().to_owned()).filter(|text| !text.is_empty()))
        .unwrap_or_else(|| match exit.code {
            Some(code) => format!("the agent exited with code {code}"),
            None => "the agent was ended by a signal".to_owned(),
        });
    cut(&text, MAX_FAILURE_TEXT)
}

/// `text` without `secret` (nothing when there is none).
fn redact(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, "[redacted]")
    }
}

/// The last `max` bytes of `text`, from a character boundary.
fn tail(text: &str, max: usize) -> String {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

/// `text` cut to `max` bytes at a character boundary.
fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}
