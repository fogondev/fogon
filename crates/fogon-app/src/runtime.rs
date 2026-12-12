//! The runtime's loop (D117): the timers and the tasks that the core leaves to the host. It
//! claims runs through a [`RuntimeLink`], runs each one with the [`RunExecutor`], sends the
//! heartbeat every 15 s and lets a person's cancel, a lost lease and the shutdown reach the agent.
//! Local mode links it in memory; a remote runtime links it over HTTP: the loop is the same.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fogon_claude_code::{ClaudeCodeConfig, ClaudeCodeDriver, PROVIDER};
use fogon_core::work::application::{Clock, HeartbeatReply};
use fogon_core::work::domain::{ClaimRequest, HEARTBEAT_MS, RunId};
use fogon_core::work::runtime::{
    ActiveRun, Begun, ExecutorConfig, ExecutorPorts, Finish, InFlightSecrets, Launcher,
    ProviderDriver, RedactingLink, RunExecutor, RuntimeLink, SecretOpener, Signal, StartGuard,
    StartInterrupt, ToolGateway, Workspace,
};
use fogon_launcher::{
    DockerLauncher, Gateway, GitWorkspace, HostLauncher, PairSbxLauncher, SbxLauncher,
};
use fogon_orchestrator_client::{
    ConfigError, RegisterError, Registration, RuntimeClient, RuntimeSpec, Timeouts,
};
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval, sleep};

use crate::SystemClock;

/// How often a run checks its batch and its limit.
const TICK: Duration = Duration::from_millis(250);
/// The pause after a claim that failed or came back at once, so a broken link never spins.
const CLAIM_BACKOFF: Duration = Duration::from_secs(1);
/// Tries to close a run when the control plane does not answer (one per second).
const FINISH_TRIES: u32 = 60;

/// What a runtime is, and how it paces itself.
#[derive(Clone)]
pub struct RuntimeSettings {
    /// The runtime's name (`local`).
    pub name: String,
    /// The providers it runs.
    pub providers: Vec<String>,
    /// Its labels.
    pub labels: Vec<String>,
    /// Runs it takes at once.
    pub slots: u32,
    /// The heartbeat period (15 s).
    pub heartbeat_every: Duration,
    /// The executor's numbers.
    pub executor: ExecutorConfig,
    /// Where it reports what it could not do (the loop never fails on it).
    pub report: Arc<dyn Fn(&str) + Send + Sync>,
    /// What decrypts the secrets of its runs, with the key only this runtime holds (S6, D143);
    /// none until it has one, and a run that has secrets then fails naming them.
    pub secrets: Option<Arc<dyn SecretOpener>>,
}

impl RuntimeSettings {
    /// The settings of a runtime with this name that runs Claude Code.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            providers: vec![PROVIDER.to_owned()],
            labels: Vec::new(),
            slots: 1,
            heartbeat_every: Duration::from_millis(HEARTBEAT_MS.unsigned_abs()),
            executor: ExecutorConfig::default(),
            report: Arc::new(|_| {}),
            secrets: None,
        }
    }
}

/// The adapters a runtime runs a provider with.
#[derive(Clone)]
pub struct RuntimeParts {
    /// Where the agent runs.
    pub launcher: Arc<dyn Launcher>,
    /// How the provider is asked and read.
    pub driver: Arc<dyn ProviderDriver>,
    /// The ticket's working directory.
    pub workspace: Arc<dyn Workspace>,
    /// The gateway the agent's tools go through, when the runtime serves one.
    pub gateway: Option<GatewayPlan>,
    /// The workspace to tell, on every claim, which repositories the project clones (the
    /// orchestrator owns them, D133).
    pub repos: Option<GitWorkspace>,
}

/// Where the runtime's tool gateway listens and how the agent reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatewayPlan {
    /// The address it listens on: the loopback of the host, or (docker on Linux, where a
    /// container reaches the host through the bridge) the bridge's gateway address. Never the
    /// unspecified address.
    pub bind: std::net::IpAddr,
    /// The TCP port (`0`: any free one).
    pub port: u16,
    /// Whether the agent runs in the sbx microVM, which reaches the host as
    /// `host.docker.internal`; else the agent shares the host and uses `127.0.0.1`.
    pub from_sandbox: bool,
}

impl GatewayPlan {
    /// The host name the agent's machine calls the host by.
    #[must_use]
    pub fn advertise(self) -> &'static str {
        if self.from_sandbox {
            "host.docker.internal"
        } else {
            "127.0.0.1"
        }
    }
}

impl RuntimeParts {
    /// The same parts with a tool gateway on the loopback `port` (`0`: any free one).
    /// `from_sandbox` is true when the agent runs in the sbx microVM.
    #[must_use]
    pub fn with_gateway(self, port: u16, from_sandbox: bool) -> Self {
        self.with_gateway_bind(
            port,
            from_sandbox,
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        )
    }

    /// The same parts with a tool gateway on `bind`.
    #[must_use]
    pub fn with_gateway_bind(
        mut self,
        port: u16,
        from_sandbox: bool,
        bind: std::net::IpAddr,
    ) -> Self {
        self.gateway = Some(GatewayPlan {
            bind,
            port,
            from_sandbox,
        });
        self
    }
}

/// Where the agent runs.
#[derive(Debug, Clone)]
pub enum LauncherKind {
    /// A plain process (development, tests).
    Host(HostLauncher),
    /// The project's Docker Sandboxes microVM.
    Sbx(SbxLauncher),
    /// One microVM per (workspace, agent, project) pair (D141): the run goes to the sandbox of its
    /// owner.
    SbxPerPair(PairSbxLauncher),
    /// One hardened container per run (servers without KVM).
    Docker(DockerLauncher),
}

/// What it takes to run Claude Code for a project set.
#[derive(Debug, Clone)]
pub struct ClaudeCodeSetup {
    /// The runtime's root: workspaces live in `<root>/work/<project>/<KEY>/`.
    pub root: PathBuf,
    /// The repositories each project clones into its workspace.
    pub repos: BTreeMap<String, Vec<String>>,
    /// Where the agent runs.
    pub launcher: LauncherKind,
    /// How `claude` is run.
    pub claude: ClaudeCodeConfig,
    /// Variables for git alone (`GIT_CONFIG_GLOBAL` in tests).
    pub git_env: Vec<(String, String)>,
}

/// The adapters of a Claude Code runtime.
#[must_use]
pub fn claude_code_parts(setup: ClaudeCodeSetup) -> RuntimeParts {
    let launcher: Arc<dyn Launcher> = match setup.launcher {
        LauncherKind::Host(host) => Arc::new(host),
        LauncherKind::Sbx(sbx) => Arc::new(sbx),
        LauncherKind::SbxPerPair(sbx) => Arc::new(sbx),
        LauncherKind::Docker(docker) => Arc::new(docker),
    };
    let workspace = GitWorkspace::new(setup.root, setup.repos).with_git_env(setup.git_env);
    RuntimeParts {
        launcher,
        driver: Arc::new(ProfileDriver::new(setup.claude)),
        workspace: Arc::new(workspace.clone()),
        gateway: None,
        repos: Some(workspace),
    }
}

/// Claude Code with the model and effort of the project's profile (D105): what the profile sets
/// wins over the runtime's own configuration.
pub struct ProfileDriver {
    base: ClaudeCodeConfig,
}

impl ProfileDriver {
    /// A driver whose defaults are `base`.
    #[must_use]
    pub fn new(base: ClaudeCodeConfig) -> Self {
        Self { base }
    }

    fn driver_for(&self, task: &fogon_core::work::application::RunTask) -> ClaudeCodeDriver {
        let profile = &task.project.profile;
        let mut config = self.base.clone();
        if let Some(model) = &profile.model {
            config.model = Some(model.clone());
        }
        if let Some(effort) = &profile.effort {
            config.effort = Some(effort.clone());
        }
        ClaudeCodeDriver::new(config)
    }
}

impl ProviderDriver for ProfileDriver {
    fn provider(&self) -> &str {
        PROVIDER
    }

    fn capabilities(&self) -> fogon_core::work::runtime::Capabilities {
        ClaudeCodeDriver::new(self.base.clone()).capabilities()
    }

    fn invocation(
        &self,
        turn: &fogon_core::work::runtime::Turn<'_>,
    ) -> Result<fogon_core::work::runtime::Invocation, fogon_core::work::runtime::DriverError> {
        self.driver_for(turn.task).invocation(turn)
    }

    fn release(&self, run: &RunId) {
        ClaudeCodeDriver::new(self.base.clone()).release(run);
    }

    fn decoder(&self) -> Box<dyn fogon_core::work::runtime::StreamDecoder> {
        ClaudeCodeDriver::new(self.base.clone()).decoder()
    }
}

/// Tells the workspace the repositories of a project each time a run of it is claimed, then
/// passes every call on.
struct RepoRecordingLink {
    inner: Arc<dyn RuntimeLink>,
    workspace: GitWorkspace,
}

#[async_trait::async_trait]
impl RuntimeLink for RepoRecordingLink {
    async fn claim(
        &self,
        request: &ClaimRequest,
    ) -> Result<
        Option<fogon_core::work::application::RunTask>,
        fogon_core::work::application::WorkError,
    > {
        let task = self.inner.claim(request).await?;
        if let Some(task) = &task {
            let urls = task
                .project
                .repos
                .iter()
                .map(|repo| repo.url.clone())
                .collect();
            self.workspace.set_repos(&task.project.name, urls);
        }
        Ok(task)
    }

    async fn heartbeat(&self) -> Result<HeartbeatReply, fogon_core::work::application::WorkError> {
        self.inner.heartbeat().await
    }

    async fn start(
        &self,
        run: &RunId,
    ) -> Result<fogon_core::work::domain::Run, fogon_core::work::application::WorkError> {
        self.inner.start(run).await
    }

    async fn events(
        &self,
        run: &RunId,
        batch: &[fogon_core::work::domain::RunEvent],
    ) -> Result<fogon_core::work::application::EventsAck, fogon_core::work::application::WorkError>
    {
        self.inner.events(run, batch).await
    }

    async fn tool(
        &self,
        run: &RunId,
        call: &fogon_core::work::runtime::ToolCall,
    ) -> Result<fogon_core::work::runtime::ToolReply, fogon_core::work::application::WorkError>
    {
        self.inner.tool(run, call).await
    }

    async fn complete(
        &self,
        run: &RunId,
        completion: fogon_core::work::application::Completion,
    ) -> Result<fogon_core::work::domain::Run, fogon_core::work::application::WorkError> {
        self.inner.complete(run, completion).await
    }
}

/// Trades a registration token for a runtime: the orchestrator answers with the runtime's token,
/// which the caller keeps (the keychain) and passes to [`build_remote_runtime`].
///
/// # Errors
/// [`RegisterError`] for a URL that is not https (loopback http is fine), a refused token or a name
/// that is taken.
pub async fn register_runtime(
    orchestrator: &str,
    registration_token: &str,
    spec: &RuntimeSpec,
) -> Result<Registration, RegisterError> {
    let (_, registration) =
        RuntimeClient::register(orchestrator, registration_token, spec, Timeouts::default())
            .await?;
    Ok(registration)
}

/// Starts a runtime that works for a remote orchestrator: the same loop as local mode over the
/// HTTP [`RuntimeLink`]. The runtime only ever calls out; it listens on no port.
///
/// # Errors
/// [`ConfigError`] for a URL that is not https (loopback http is fine) or a token that cannot be
/// sent.
pub fn build_remote_runtime(
    orchestrator: &str,
    runtime_token: &str,
    parts: RuntimeParts,
    settings: RuntimeSettings,
) -> Result<RuntimeHandle, ConfigError> {
    let link = Arc::new(RuntimeClient::new(orchestrator, runtime_token)?);
    Ok(start_runtime(link, parts, Arc::new(SystemClock), settings))
}

type Channels = Arc<Mutex<HashMap<RunId, mpsc::UnboundedSender<HeartbeatReply>>>>;

/// A running runtime: stops it and waits for its tasks.
pub struct RuntimeHandle {
    stop: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
    gateway: Option<Arc<Gateway>>,
}

impl RuntimeHandle {
    /// Stops claiming, kills the agents that are running (their leases lapse and the control plane
    /// takes the runs back) and waits for the tasks.
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        for task in self.tasks {
            let _ = task.await;
        }
    }

    /// Adds a task that ends with the runtime (a sweeper, a server).
    pub fn adopt(&mut self, task: JoinHandle<()>) {
        self.tasks.push(task);
    }

    /// The address of the tool gateway, when the runtime serves one.
    #[must_use]
    pub fn gateway_addr(&self) -> Option<std::net::SocketAddr> {
        self.gateway.as_ref().map(|gateway| gateway.local_addr())
    }

    /// A receiver that turns `true` when the runtime is stopping.
    #[must_use]
    pub fn stopping(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }
}

/// Starts a runtime: the claim loop and the heartbeat. A provider Fogón does not admit (D147) is
/// reported and the runtime claims nothing.
#[must_use]
pub fn start_runtime(
    link: Arc<dyn RuntimeLink>,
    parts: RuntimeParts,
    clock: Arc<dyn Clock>,
    settings: RuntimeSettings,
) -> RuntimeHandle {
    let (stop, stopping) = watch::channel(false);
    // A provider without every capability the guardrails stand on never runs (D147).
    if let Err(refused) = fogon_core::work::runtime::admit(parts.driver.as_ref()) {
        (settings.report)(&refused.0);
        return RuntimeHandle {
            stop,
            tasks: Vec::new(),
            gateway: None,
        };
    }
    let channels: Channels = Arc::default();
    let link: Arc<dyn RuntimeLink> = match parts.repos.clone() {
        Some(workspace) => Arc::new(RepoRecordingLink {
            inner: link,
            workspace,
        }),
        None => link,
    };
    // The gateway is the runtime's: it listens on the loopback only and goes down with it. Its
    // calls go through a link that redacts the secrets of the run they come from (S6).
    let in_flight = InFlightSecrets::default();
    let tools_link: Arc<dyn RuntimeLink> =
        Arc::new(RedactingLink::new(link.clone(), in_flight.clone()));
    let gateway = parts.gateway.and_then(|plan| {
        let bind = std::net::SocketAddr::new(plan.bind, plan.port);
        match Gateway::start_now(tools_link, bind, plan.advertise()) {
            Ok(gateway) => Some(Arc::new(gateway)),
            Err(error) => {
                (settings.report)(&format!("the tool gateway did not start: {error}"));
                None
            }
        }
    });
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: parts.launcher,
            driver: parts.driver,
            workspace: parts.workspace,
            clock,
            gateway: gateway
                .clone()
                .map(|gateway| gateway as Arc<dyn ToolGateway>),
        },
        settings.executor.clone(),
    )
    .with_secrets(settings.secrets.clone())
    .with_in_flight(in_flight);
    let heartbeat = tokio::spawn(heartbeat_loop(
        link.clone(),
        channels.clone(),
        settings.clone(),
        stopping.clone(),
    ));
    let claims = tokio::spawn(claim_loop(link, executor, channels, settings, stopping));
    RuntimeHandle {
        stop,
        tasks: vec![heartbeat, claims],
        gateway,
    }
}

async fn heartbeat_loop(
    link: Arc<dyn RuntimeLink>,
    channels: Channels,
    settings: RuntimeSettings,
    mut stopping: watch::Receiver<bool>,
) {
    let mut ticks = interval(settings.heartbeat_every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = stopping.changed() => return,
            _ = ticks.tick() => {}
        }
        match link.heartbeat().await {
            Ok(reply) => {
                if let Ok(channels) = channels.lock() {
                    for sender in channels.values() {
                        let _ = sender.send(reply.clone());
                    }
                }
            }
            Err(error) => (settings.report)(&format!("heartbeat failed: {error}")),
        }
    }
}

async fn claim_loop(
    link: Arc<dyn RuntimeLink>,
    executor: RunExecutor,
    channels: Channels,
    settings: RuntimeSettings,
    mut stopping: watch::Receiver<bool>,
) {
    let slots = Arc::new(Semaphore::new(settings.slots as usize));
    let mut runs: Vec<JoinHandle<()>> = Vec::new();
    loop {
        runs.retain(|run| !run.is_finished());
        let permit = tokio::select! {
            _ = stopping.changed() => break,
            permit = slots.clone().acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => break,
            },
        };
        let request = ClaimRequest {
            runtime: settings.name.clone(),
            free_slots: 1,
            providers: settings.providers.clone(),
            labels: settings.labels.clone(),
            talk: true,
        };
        let began = tokio::time::Instant::now();
        let claimed = tokio::select! {
            _ = stopping.changed() => break,
            claimed = link.claim(&request) => claimed,
        };
        match claimed {
            Ok(Some(task)) => {
                let (tx, rx) = mpsc::unbounded_channel();
                if let Ok(mut channels) = channels.lock() {
                    channels.insert(task.run.id.clone(), tx);
                }
                let (executor, channels, report) =
                    (executor.clone(), channels.clone(), settings.report.clone());
                let stopping = stopping.clone();
                runs.push(tokio::spawn(async move {
                    let run = task.run.id.clone();
                    let mut rx = rx;
                    let started = {
                        let mut watch = StartWatch {
                            run: run.clone(),
                            heartbeats: &mut rx,
                            shutdown: stopping.clone(),
                        };
                        executor.begin_watched(task, &mut watch).await
                    };
                    match started {
                        Ok(Begun::Running(active)) => drive(*active, rx, stopping, &report).await,
                        Ok(Begun::Ended(_)) => {}
                        Err(error) => report(&format!("run {run} did not start: {error}")),
                    }
                    if let Ok(mut channels) = channels.lock() {
                        channels.remove(&run);
                    }
                    drop(permit);
                }));
            }
            Ok(None) => {
                drop(permit);
                // A link that answers "nothing" at once (a double, a waker that never waits) must
                // not turn the loop into a spin.
                if began.elapsed() < CLAIM_BACKOFF / 4 {
                    tokio::select! {
                        _ = stopping.changed() => break,
                        () = sleep(CLAIM_BACKOFF / 4) => {}
                    }
                }
            }
            Err(error) => {
                drop(permit);
                (settings.report)(&format!("claim failed: {error}"));
                tokio::select! {
                    _ = stopping.changed() => break,
                    () = sleep(CLAIM_BACKOFF) => {}
                }
            }
        }
    }
    for run in runs {
        let _ = run.await;
    }
}

/// Watches the `before_start` scripts of a run (they run before its [`ActiveRun`] and its loop
/// exist): the budget they are given, the cancel and lost-lease news of the heartbeat, and the
/// runtime's shutdown. The lease is renewed meanwhile by the heartbeat loop, which covers every
/// run the runtime holds.
struct StartWatch<'a> {
    run: fogon_core::work::domain::RunId,
    heartbeats: &'a mut mpsc::UnboundedReceiver<HeartbeatReply>,
    shutdown: watch::Receiver<bool>,
}

#[async_trait::async_trait]
impl StartGuard for StartWatch<'_> {
    async fn interrupted(&mut self, within: Duration) -> StartInterrupt {
        let deadline = sleep(within);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                () = &mut deadline => return StartInterrupt::TimedOut,
                _ = self.shutdown.changed() => return StartInterrupt::LeaseLost,
                reply = self.heartbeats.recv() => match reply {
                    Some(reply) if reply.lost.contains(&self.run) => {
                        return StartInterrupt::LeaseLost;
                    }
                    Some(reply) if reply.cancel.contains(&self.run) => {
                        return StartInterrupt::Cancelled;
                    }
                    // Not renewed: the run left this runtime's leases (a person cancelled it
                    // while it was only claimed, or it ended elsewhere). Nothing to report.
                    Some(reply) if !reply.renewed.contains(&self.run) => {
                        return StartInterrupt::LeaseLost;
                    }
                    Some(_) => {}
                    None => std::future::pending::<()>().await,
                },
            }
        }
    }
}

/// Applies a step's signal: the first stop of a run is run in the background, so lines keep being
/// read (and the pipe never fills) while SIGTERM waits its grace.
fn react(run: &mut ActiveRun, signal: Signal, stopping: &mut bool) {
    if *stopping {
        return;
    }
    if let Some(abort) = run.abort(signal) {
        *stopping = true;
        tokio::spawn(abort.run());
    }
}

/// One run, from its first line to its close.
async fn drive(
    mut run: ActiveRun,
    mut heartbeats: mpsc::UnboundedReceiver<HeartbeatReply>,
    mut shutdown: watch::Receiver<bool>,
    report: &Arc<dyn Fn(&str) + Send + Sync>,
) {
    let mut ticks = interval(TICK);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut stopping = false;
    loop {
        tokio::select! {
            line = run.next_line() => {
                if let Some(line) = line {
                    let signal = run.accept(&line);
                    react(&mut run, signal, &mut stopping);
                    if run.flush_due() {
                        flush(&mut run, &mut stopping, report).await;
                    }
                } else {
                    match close(&mut run, report).await {
                        Finish::Relaunched => stopping = false,
                        Finish::Completed(_) | Finish::LeaseLost => return,
                    }
                }
            }
            _ = ticks.tick() => {
                if run.flush_due() {
                    flush(&mut run, &mut stopping, report).await;
                }
                let signal = run.check_limit();
                react(&mut run, signal, &mut stopping);
            }
            Some(reply) = heartbeats.recv() => {
                let signal = run.apply_heartbeat(&reply);
                react(&mut run, signal, &mut stopping);
            }
            _ = shutdown.changed() => {
                // The runtime goes down: the agent dies and the lease lapses, which sends the run
                // back to the queue. Nothing is reported for a run that is still unfinished.
                if let Some(abort) = run.abort(Signal::LeaseLost) {
                    abort.run().await;
                }
                return;
            }
        }
    }
}

async fn flush(run: &mut ActiveRun, stopping: &mut bool, report: &Arc<dyn Fn(&str) + Send + Sync>) {
    match run.flush().await {
        Ok(signal) => react(run, signal, stopping),
        Err(error) => report(&format!(
            "events of {} kept for later: {error}",
            run.run_id()
        )),
    }
}

/// Closes the run, trying again once a second while the control plane does not answer.
async fn close(run: &mut ActiveRun, report: &Arc<dyn Fn(&str) + Send + Sync>) -> Finish {
    for _ in 0..FINISH_TRIES {
        match run.finish().await {
            Ok(finish) => return finish,
            Err(error) => {
                report(&format!("closing {} failed: {error}", run.run_id()));
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
    Finish::LeaseLost
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use std::path::Path;

    use fogon_core::work::application::{PostMessage, RunTask, WorkStore};
    use fogon_core::work::domain::Origin;
    use fogon_core::work::runtime::{LocalLink, Turn, TurnSecrets};
    use fogon_core::work::testing::Harness;

    use super::*;
    use crate::local::NotifyWaker;

    fn claim_request() -> ClaimRequest {
        ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: Vec::new(),
            talk: false,
        }
    }

    async fn claimed(harness: &Harness) -> RunTask {
        harness
            .plane
            .post_message(PostMessage {
                project: "fogon".to_owned(),
                ticket: None,
                text: "Fix it".to_owned(),
                submission_id: None,
                origin: Origin::Chat,
            })
            .await
            .unwrap();
        harness
            .plane
            .claim_once(&claim_request())
            .await
            .unwrap()
            .unwrap()
    }

    fn turn(task: &RunTask) -> Turn<'_> {
        Turn {
            task,
            workdir: Path::new("/work/fogon/FOGO-1"),
            resume: None,
            session_lost: false,
            access: None,
            secrets: TurnSecrets::default(),
        }
    }

    fn args(driver: &ProfileDriver, task: &RunTask) -> Vec<String> {
        driver.invocation(&turn(task)).unwrap().args
    }

    fn pair(args: &[String], flag: &str) -> Option<String> {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1).cloned())
    }

    /// The stub driver of a provider that lacks an end hook.
    struct WithoutEndHook;

    #[allow(clippy::unnecessary_literal_bound)] // the trait's signature
    impl ProviderDriver for WithoutEndHook {
        fn provider(&self) -> &str {
            "claude-code"
        }
        fn capabilities(&self) -> fogon_core::work::runtime::Capabilities {
            fogon_core::work::runtime::Capabilities {
                end_hook: false,
                ..fogon_core::work::runtime::Capabilities::ALL
            }
        }
        fn invocation(
            &self,
            turn: &Turn<'_>,
        ) -> Result<fogon_core::work::runtime::Invocation, fogon_core::work::runtime::DriverError>
        {
            fogon_core::work::runtime::testing::StubDriver.invocation(turn)
        }
        fn decoder(&self) -> Box<dyn fogon_core::work::runtime::StreamDecoder> {
            fogon_core::work::runtime::testing::StubDriver.decoder()
        }
    }

    fn watch_over<'a>(
        rx: &'a mut mpsc::UnboundedReceiver<HeartbeatReply>,
        run: &RunTask,
    ) -> (StartWatch<'a>, watch::Sender<bool>) {
        let (tx, shutdown) = watch::channel(false);
        (
            StartWatch {
                run: run.run.id.clone(),
                heartbeats: rx,
                shutdown,
            },
            tx,
        )
    }

    async fn within_a_second(
        guard: &mut StartWatch<'_>,
        budget: Duration,
    ) -> Option<StartInterrupt> {
        tokio::time::timeout(Duration::from_secs(1), guard.interrupted(budget))
            .await
            .ok()
    }

    #[tokio::test]
    async fn the_watch_over_before_start_times_out_obeys_cancel_and_lost_and_shutdown() {
        let harness = Harness::new();
        let task = claimed(&harness).await;
        let (send, mut rx) = mpsc::unbounded_channel();
        let (mut guard, shutdown) = watch_over(&mut rx, &task);
        // The budget ends it.
        assert_eq!(
            within_a_second(&mut guard, Duration::from_millis(30)).await,
            Some(StartInterrupt::TimedOut)
        );
        // News of other runs changes nothing; a cancel of this one stops it.
        let other = HeartbeatReply {
            renewed: vec![task.run.id.clone()],
            cancel: vec![fogon_core::work::domain::RunId::new("other".to_owned())],
            ..HeartbeatReply::default()
        };
        send.send(other).unwrap();
        send.send(HeartbeatReply {
            cancel: vec![task.run.id.clone()],
            ..HeartbeatReply::default()
        })
        .unwrap();
        assert_eq!(
            within_a_second(&mut guard, Duration::from_secs(60)).await,
            Some(StartInterrupt::Cancelled)
        );
        send.send(HeartbeatReply {
            lost: vec![task.run.id.clone()],
            ..HeartbeatReply::default()
        })
        .unwrap();
        assert_eq!(
            within_a_second(&mut guard, Duration::from_secs(60)).await,
            Some(StartInterrupt::LeaseLost)
        );
        // The runtime going down is a lost lease: the script dies and the run is requeued.
        shutdown.send(true).unwrap();
        assert_eq!(
            within_a_second(&mut guard, Duration::from_secs(60)).await,
            Some(StartInterrupt::LeaseLost)
        );
    }

    #[tokio::test]
    async fn a_person_cancelling_a_run_still_in_before_start_stops_its_script() {
        // A claimed run that is cancelled leaves the runtime's leases at once: the next heartbeat
        // does not renew it, and that is what the watch must hear.
        let harness = Harness::new();
        let task = claimed(&harness).await;
        let (send, mut rx) = mpsc::unbounded_channel();
        let (mut guard, _shutdown) = watch_over(&mut rx, &task);
        let renewed = harness
            .plane
            .heartbeat(&claim_request().runtime)
            .await
            .unwrap();
        assert_eq!(renewed.renewed, vec![task.run.id.clone()]);
        send.send(renewed).unwrap();
        harness.plane.cancel_ticket(&task.ticket.key).await.unwrap();
        send.send(
            harness
                .plane
                .heartbeat(&claim_request().runtime)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            within_a_second(&mut guard, Duration::from_secs(60)).await,
            Some(StartInterrupt::LeaseLost)
        );
    }

    #[tokio::test]
    async fn a_runtime_never_claims_for_a_provider_fogon_does_not_admit() {
        use fogon_core::work::runtime::testing::{ScriptedLauncher, StubWorkspace};
        let harness = Harness::new();
        let reported: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let mut settings = RuntimeSettings::new("local");
        settings.heartbeat_every = Duration::from_millis(20);
        let sink = reported.clone();
        settings.report = Arc::new(move |text: &str| sink.lock().unwrap().push(text.to_owned()));
        let parts = RuntimeParts {
            launcher: Arc::new(ScriptedLauncher::new(Vec::new())),
            driver: Arc::new(WithoutEndHook),
            workspace: Arc::new(StubWorkspace {
                dir: std::env::temp_dir(),
                refuse: None,
            }),
            gateway: None,
            repos: None,
        };
        let link = Arc::new(LocalLink::new(
            harness.plane.clone(),
            "local",
            Arc::new(NotifyWaker::default()),
        ));
        let handle = start_runtime(link, parts, harness.clock.clone(), settings);
        harness
            .plane
            .post_message(PostMessage {
                project: "fogon".to_owned(),
                ticket: None,
                text: "Fix it".to_owned(),
                submission_id: None,
                origin: Origin::Chat,
            })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        handle.stop().await;
        assert!(
            harness
                .plane
                .claim_once(&claim_request())
                .await
                .unwrap()
                .is_some(),
            "the run is still waiting"
        );
        assert_eq!(
            *reported.lock().unwrap(),
            [
                "the provider claude-code cannot run in Fogón: it lacks an end hook that can reject done"
            ]
        );
    }

    #[tokio::test]
    async fn the_profile_model_and_effort_win_over_the_runtime_defaults() {
        let harness = Harness::with_profile(|profile| {
            profile.model = Some("opus".to_owned());
            profile.effort = Some("high".to_owned());
        });
        let task = claimed(&harness).await;
        let base = ClaudeCodeConfig {
            model: Some("sonnet".to_owned()),
            effort: Some("low".to_owned()),
            allow_unguarded: true,
            ..ClaudeCodeConfig::default()
        };
        let args = args(&ProfileDriver::new(base), &task);
        assert_eq!(pair(&args, "--model").as_deref(), Some("opus"));
        assert_eq!(pair(&args, "--effort").as_deref(), Some("high"));
    }

    #[tokio::test]
    async fn a_turn_runs_with_the_talk_model_and_effort_and_falls_back_to_the_agents() {
        use fogon_core::work::application::OpenConversation;
        use fogon_core::work::domain::{AgentName, WorkspaceName};

        let harness = Harness::with_profile(|profile| {
            profile.model = Some("opus".to_owned());
            profile.effort = Some("high".to_owned());
        });
        let workspace = WorkspaceName::default();
        let name = AgentName::new("fogon-agent").unwrap();
        let mut agent = harness
            .plane
            .agent(&workspace, &name)
            .await
            .unwrap()
            .unwrap();
        agent.talk_settings.model = Some("sonnet".to_owned());
        harness.plane.put_agent(agent).await.unwrap();
        let conversation = harness
            .plane
            .open_conversation(
                &workspace,
                OpenConversation {
                    agent: name,
                    project: Some("fogon".to_owned()),
                    title: None,
                },
            )
            .await
            .unwrap();
        harness
            .plane
            .post_conversation_message(&workspace, &conversation.id, "hello")
            .await
            .unwrap();
        let mut request = claim_request();
        request.talk = true;
        let task = harness.plane.claim_once(&request).await.unwrap().unwrap();
        assert!(task.run.is_turn());
        let base = ClaudeCodeConfig {
            mcp_config: Some(r#"{"mcpServers":{}}"#.to_owned()),
            sandbox_files_dir: Some(PathBuf::from("/run/fogon-run-files")),
            guard: Some(fogon_claude_code::GuardConfig {
                program: "/opt/fogon/bin/fogon".to_owned(),
                open_commands: true,
                stack: Vec::new(),
            }),
            ..ClaudeCodeConfig::default()
        };
        let args = args(&ProfileDriver::new(base), &task);
        assert_eq!(pair(&args, "--model").as_deref(), Some("sonnet"));
        assert_eq!(
            pair(&args, "--effort").as_deref(),
            Some("high"),
            "no talk effort: the agent's own"
        );
    }

    #[tokio::test]
    async fn a_profile_without_a_model_keeps_the_runtime_default() {
        let harness = Harness::new();
        let task = claimed(&harness).await;
        let base = ClaudeCodeConfig {
            model: Some("sonnet".to_owned()),
            allow_unguarded: true,
            ..ClaudeCodeConfig::default()
        };
        let args = args(&ProfileDriver::new(base), &task);
        assert_eq!(pair(&args, "--model").as_deref(), Some("sonnet"));
        assert_eq!(pair(&args, "--effort"), None);
    }

    #[tokio::test]
    async fn a_claim_tells_the_workspace_the_repos_of_the_project() {
        let harness = Harness::new();
        let mut project = harness.store.project("fogon").await.unwrap().unwrap();
        project.repos = vec![fogon_core::work::domain::Repo {
            url: "https://github.com/fogondev/fogon".to_owned(),
            home: true,
        }];
        harness.store.put_project(&project).await.unwrap();
        let workspace = GitWorkspace::new(PathBuf::from("/nowhere"), BTreeMap::new());
        let inner = Arc::new(LocalLink::new(
            harness.plane.clone(),
            "local",
            Arc::new(NotifyWaker::default()),
        ));
        let link = RepoRecordingLink {
            inner,
            workspace: workspace.clone(),
        };
        assert_eq!(workspace.repos_of("fogon"), Vec::<String>::new());
        harness
            .plane
            .post_message(PostMessage {
                project: "fogon".to_owned(),
                ticket: None,
                text: "Fix it".to_owned(),
                submission_id: None,
                origin: Origin::Chat,
            })
            .await
            .unwrap();
        let task = link.claim(&claim_request()).await.unwrap();
        assert!(task.is_some());
        assert_eq!(
            workspace.repos_of("fogon"),
            ["https://github.com/fogondev/fogon"]
        );
    }
}
