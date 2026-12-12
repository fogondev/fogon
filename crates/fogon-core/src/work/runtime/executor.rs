//! The runtime's use case: take a claimed run to its end (D117, D127).
//!
//! Core holds no loop and no timer: [`RunExecutor::begin`] prepares and launches, and the
//! [`ActiveRun`] it returns offers steps (`accept` a line, `flush` the batch, `apply_heartbeat`,
//! `check_limit`, `finish`). The host (tokio, in `fogon-app`) calls them on its own schedule:
//! every line, every second, every 15 s.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::driver::{ProviderDriver, StreamDecoder, ToolAccess, Turn};
use super::launcher::{Canceller, Launcher, Process, ProcessExit, RunOwner};
use super::link::RuntimeLink;
use super::secrets::{self, HeldSecrets, InFlightSecrets, RunSecrets, SecretOpener};
use super::workspace::Workspace;
use crate::work::application::{Clock, Completion, HeartbeatReply, RunTask, WorkError};
use crate::work::domain::{
    AgentName, DomainError, MAX_BATCH_EVENTS, Run, RunEvent, RunId, TicketResult,
};

/// Failed flushes of one call that the orchestrator answers with a gap before giving up.
const MAX_GAP_RETRIES: u32 = 3;
/// The cap of the summary a run leaves on the ticket when the agent delivered nothing.
const MAX_SUMMARY_BYTES: usize = 4_000;
/// The cap of a failure's text.
const MAX_FAILURE_TEXT: usize = 300;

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
        // While the run lives, what its agent sends through the tool gateway is redacted too.
        let held = self.in_flight.hold(&run, &secrets);
        let workdir = match self
            .ports
            .workspace
            .prepare_for(&task.project.name, task.agent.as_ref(), &task.ticket.key)
            .await
        {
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
        })
        .map_err(|error| ("driver_failed", error.to_string()))?;
    // The secrets of the run travel in its environment (the launchers put that in a private env
    // file, never on a command line) and nowhere else: not the prompt, not the arguments.
    invocation
        .env
        .extend(secrets.env.iter().map(|(k, v)| (k.clone(), v.clone())));
    let owner = RunOwner {
        workspace: task.project.workspace.to_string(),
        agent: task.agent.as_ref().map_or_else(
            || AgentName::derived_from(&task.project.name, |_| false).to_string(),
            ToString::to_string,
        ),
        project: task.project.name.clone(),
        before_start: None,
    };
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
        if self.flush().await? == Signal::LeaseLost {
            return Ok(Finish::LeaseLost);
        }
        let mut completion = match self.stop {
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
            Some(StopReason::EventsLost) => Completion::failed(
                "events_lost",
                "the control plane did not answer for too long and the run's events no longer fit",
            ),
            None if exit.success() && end.error.is_none() => {
                let mut done = Completion::succeeded();
                done.result = end.text.as_deref().map(|text| TicketResult {
                    summary: cut(&self.scrub(text), MAX_SUMMARY_BYTES),
                    pull_requests: Vec::new(),
                });
                done
            }
            None => Completion::failed(
                "agent_failed",
                &self.scrub(&failure_text(&exit, end.error.as_deref())),
            ),
        };
        completion.outcome.usage = self.decoder.usage();
        completion.outcome.session = self.decoder.session();
        self.close(completion).await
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

/// `text` cut to `max` bytes at a character boundary.
fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}
