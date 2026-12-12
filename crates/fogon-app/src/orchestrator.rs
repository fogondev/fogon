//! The orchestrator as a server: the control plane and the auth service over one SQLite database,
//! the HTTP API on top, and the loop that sweeps expired leases.

use std::future::Future;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use brasa_core::Brasa;
use brasa_core::application::ports::{NoEvidence, SystemClock as BrasaClock};
use brasa_core::domain::Policy;
use brasa_sqlite::SqliteStore;
use fogon_brasa::{BrasaTools, ProjectWorkspaces, WorkTools};
use fogon_core::work::application::{
    AuditLog, AuthError, AuthService, Clock, ControlPlane, EmptyPromptSource, HarnessCatalog,
    HarnessPromptSource, MemoryPacks, NoTools, Ports, PromptSource, SecretService, TokenKind,
    ToolHost, TriggerPoller, TriggerService, WorkError,
};
use fogon_orchestrator_http::{EventHub, OrchestratorApi, Sha256Tokens, TokioWaker};
use fogon_sqlite::SqliteWorkStore;
use tokio::net::TcpListener;

use crate::{SystemClock, UuidIds};

/// How often the expired leases are looked for.
pub const SERVER_SWEEP_EVERY: Duration = Duration::from_secs(10);

/// A clock that runs `scale` times faster than the wall clock, from the instant it was built.
///
/// A test hook, never a production default: with it a process test shortens the 60 s lease and the
/// 10 s sweep to a couple of seconds without a second code path in the control plane.
#[derive(Debug, Clone)]
pub struct ScaledClock {
    origin_ms: i64,
    started: Instant,
    scale: u32,
}

impl ScaledClock {
    /// A clock that starts now and runs `scale` times faster (at least 1).
    #[must_use]
    pub fn new(scale: u32) -> Self {
        Self {
            origin_ms: SystemClock.now_ms(),
            started: Instant::now(),
            scale: scale.max(1),
        }
    }
}

impl Clock for ScaledClock {
    fn now_ms(&self) -> i64 {
        let elapsed = i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX);
        self.origin_ms
            .saturating_add(elapsed.saturating_mul(i64::from(self.scale)))
    }
}

/// How the server paces itself. The default is production's: the wall clock and a 10 s sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerTuning {
    /// How many times faster than real time the control plane's clock runs (1 in production).
    pub clock_scale: u32,
    /// Read the events of the repositories the triggers list through the user's `gh`, this often
    /// (S13, D159: the poll of a local orchestrator). `None`: no polling, only signed webhooks.
    pub poll_github: Option<Duration>,
}

impl Default for ServerTuning {
    fn default() -> Self {
        Self {
            clock_scale: 1,
            poll_github: None,
        }
    }
}

impl ServerTuning {
    fn sweep_every(self) -> Duration {
        SERVER_SWEEP_EVERY / self.clock_scale.max(1)
    }
}

/// What the orchestrator needs to talk to the agents: the harness of each project (the base prompt
/// and the profile) and, optionally, the memory of the projects (Brasa, D128).
pub struct AgentWiring {
    /// The harness each project's agent runs with.
    pub catalog: Arc<dyn HarnessCatalog>,
    /// Brasa's database. `None`: the agents have the work tools and no memory.
    pub memory_db: Option<std::path::PathBuf>,
    /// Projects whose agent reads outside text (D67): what it remembers is tainted.
    pub reading_outside: Vec<String>,
}

/// The workspace of a project, read from the control plane: the first segment of its Brasa
/// space (D146).
struct PlaneWorkspaces(ControlPlane);

#[async_trait::async_trait]
impl ProjectWorkspaces for PlaneWorkspaces {
    async fn workspace_of(&self, project: &str) -> Result<Option<String>, String> {
        let projects = self.0.projects().await.map_err(|e| e.to_string())?;
        Ok(projects
            .into_iter()
            .find(|p| p.name == project)
            .map(|p| p.workspace.to_string()))
    }

    async fn default_agent_of(&self, project: &str) -> Result<Option<String>, String> {
        let projects = self.0.projects().await.map_err(|e| e.to_string())?;
        Ok(projects
            .into_iter()
            .find(|p| p.name == project)
            .and_then(|p| p.default_agent)
            .map(|a| a.to_string()))
    }

    async fn projects_in(&self, workspace: &str) -> Result<Vec<String>, String> {
        let projects = self.0.projects().await.map_err(|e| e.to_string())?;
        Ok(projects
            .into_iter()
            .filter(|p| p.workspace.to_string() == workspace)
            .map(|p| p.name)
            .collect())
    }
}

/// The prompt source and the tool host the orchestrator serves agents with.
pub(crate) async fn agent_ports(
    wiring: &AgentWiring,
    plane: &ControlPlane,
) -> Result<(Arc<dyn PromptSource>, Arc<dyn ToolHost>), WorkError> {
    let mut prompts = HarnessPromptSource::new(wiring.catalog.clone());
    let mut tools = WorkTools::new(plane.clone()).reading_outside(wiring.reading_outside.clone());
    if let Some(path) = &wiring.memory_db {
        let store = SqliteStore::open(path)
            .await
            .map_err(|error| WorkError::Unavailable(format!("the memory database: {error}")))?;
        let brasa = Brasa::new(store, NoEvidence, BrasaClock, Policy::default());
        let memory = Arc::new(
            BrasaTools::new(Arc::new(brasa))
                .reading_outside(wiring.reading_outside.clone())
                .in_workspaces(Arc::new(PlaneWorkspaces(plane.clone()))),
        );
        prompts = prompts.with_memory(memory.clone() as Arc<dyn MemoryPacks>);
        tools = tools.with_memory(memory);
    }
    Ok((Arc::new(prompts), Arc::new(tools)))
}

/// A built orchestrator server, not yet listening.
#[derive(Clone)]
pub struct OrchestratorServer {
    /// The use cases.
    pub control_plane: ControlPlane,
    /// Tokens and the runtime registry.
    pub auth: AuthService,
    hub: Arc<EventHub>,
    api: OrchestratorApi,
    sweep_every: Duration,
    poller: Option<(Arc<TriggerPoller>, Duration)>,
}

/// Builds the server over the state database at `state_path` (created and migrated when missing).
/// `tools` serves the agents' tool calls; `None` answers every tool with an error.
///
/// # Errors
/// [`WorkError::Unavailable`] when the database cannot be opened or the system cannot give random
/// bytes for the event epoch.
pub async fn build_orchestrator_server(
    state_path: &Path,
    tools: Option<Arc<dyn ToolHost>>,
) -> Result<OrchestratorServer, WorkError> {
    build_orchestrator_server_tuned(state_path, tools, ServerTuning::default()).await
}

/// Like [`build_orchestrator_server`] with explicit pacing (the process tests speed the clock up).
///
/// # Errors
/// As [`build_orchestrator_server`].
pub async fn build_orchestrator_server_tuned(
    state_path: &Path,
    tools: Option<Arc<dyn ToolHost>>,
    tuning: ServerTuning,
) -> Result<OrchestratorServer, WorkError> {
    build_server(state_path, Agents::Given(tools), tuning).await
}

/// The orchestrator with the agents' own prompt and work tools: the prompt comes from the
/// harness function, the tools run on the control plane and memory goes through Brasa.
///
/// # Errors
/// As [`build_orchestrator_server`], and when the memory database cannot be opened.
pub async fn build_orchestrator_server_for_agents(
    state_path: &Path,
    wiring: AgentWiring,
    tuning: ServerTuning,
) -> Result<OrchestratorServer, WorkError> {
    build_server(state_path, Agents::Wired(wiring), tuning).await
}

enum Agents {
    Given(Option<Arc<dyn ToolHost>>),
    Wired(AgentWiring),
}

async fn build_server(
    state_path: &Path,
    agents: Agents,
    tuning: ServerTuning,
) -> Result<OrchestratorServer, WorkError> {
    let store = Arc::new(SqliteWorkStore::open(state_path).await?);
    let hub = Arc::new(EventHub::new().map_err(WorkError::Unavailable)?);
    let waker = Arc::new(TokioWaker::default());
    let clock: Arc<dyn Clock> = if tuning.clock_scale > 1 {
        Arc::new(ScaledClock::new(tuning.clock_scale))
    } else {
        Arc::new(SystemClock)
    };
    let ids = Arc::new(UuidIds);
    // The tools need the control plane, and the control plane needs the prompt source: the work
    // tools are made over a plane with no prompts (they never claim a run) and the real one is
    // built with the prompt source after.
    let (prompts, tools) = match agents {
        Agents::Given(tools) => (
            Arc::new(EmptyPromptSource) as Arc<dyn PromptSource>,
            tools.unwrap_or_else(|| Arc::new(NoTools)),
        ),
        Agents::Wired(wiring) => {
            let bare = crate::control_plane(Ports {
                store: store.clone(),
                clock: clock.clone(),
                ids: ids.clone(),
                bus: hub.clone(),
                waker: waker.clone(),
                prompts: Arc::new(EmptyPromptSource),
            });
            agent_ports(&wiring, &bare).await?
        }
    };
    let control_plane = crate::control_plane(Ports {
        store: store.clone(),
        clock: clock.clone(),
        ids: ids.clone(),
        bus: hub.clone(),
        waker: waker.clone(),
        prompts,
    });
    let audit: Arc<dyn AuditLog> = store.clone();
    // The secrets are end-to-end encrypted ciphertext in the same state database (S6, D143).
    let secrets = SecretService::new(store.clone(), store.clone(), store.clone(), clock.clone());
    // The triggers (S13): GitHub webhooks that wake agents, with their secrets and deliveries in the
    // same state database.
    let triggers = TriggerService::new(store.clone(), control_plane.clone(), clock.clone());
    let poller = poller_for(&triggers, &control_plane, tuning);
    let auth = AuthService::new(store, Arc::new(Sha256Tokens), clock, ids);
    let api = OrchestratorApi::new(control_plane.clone(), auth.clone(), waker, hub.clone())
        .with_tools(tools)
        .with_audit_log(audit)
        .with_secrets(secrets)
        .with_triggers(triggers);
    Ok(OrchestratorServer {
        control_plane,
        auth,
        hub,
        api,
        sweep_every: tuning.sweep_every(),
        poller,
    })
}

/// The poller of GitHub events, when asked for and there is a usable `gh` (never a real one in
/// tests: it is off unless the tuning turns it on).
fn poller_for(
    triggers: &TriggerService,
    plane: &ControlPlane,
    tuning: ServerTuning,
) -> Option<(Arc<TriggerPoller>, Duration)> {
    let every = tuning.poll_github?;
    let gh = fogon_host_runtime::CliProbe::from_process().gh_path()?;
    let source = Arc::new(fogon_github::GhForge::new(gh).ok()?);
    Some((
        Arc::new(TriggerPoller::new(triggers.clone(), plane.clone(), source)),
        every,
    ))
}

impl OrchestratorServer {
    /// The HTTP router.
    pub fn router(&self) -> axum::Router {
        self.api.router()
    }

    /// Issues a new admin token (the `--init-token` of a first start). The secret is returned once;
    /// the caller prints it and nothing else keeps it.
    ///
    /// # Errors
    /// [`AuthError`] when the store fails.
    pub async fn bootstrap_admin(&self, label: &str) -> Result<String, AuthError> {
        Ok(self.auth.issue(TokenKind::Admin, label, None).await?.secret)
    }

    /// Serves until `shutdown` resolves: the HTTP API plus the lease sweep (every [`SERVER_SWEEP_EVERY`] unless tuned).
    /// On shutdown the event streams are told to end so the graceful stop does not wait for them.
    ///
    /// # Errors
    /// The I/O error of the server.
    pub async fn serve(
        self,
        listener: TcpListener,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> io::Result<()> {
        let sweeper = {
            let plane = self.control_plane.clone();
            let every = self.sweep_every;
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(every);
                loop {
                    tick.tick().await;
                    // A failed pass (a run changed under it) is retried by the next one.
                    let _ = plane.sweep_leases().await;
                }
            })
        };
        let poller = self.poller.clone().map(|(poller, every)| {
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(every);
                loop {
                    tick.tick().await;
                    // A repository that cannot be read is tried again by the next pass.
                    let _ = poller.poll_once().await;
                }
            })
        });
        let hub = self.hub.clone();
        let result = axum::serve(listener, self.router())
            .with_graceful_shutdown(async move {
                shutdown.await;
                hub.stop();
            })
            .await;
        sweeper.abort();
        if let Some(poller) = poller {
            poller.abort();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scaled_clock_runs_faster_and_the_default_tuning_is_production_pacing() {
        let clock = ScaledClock::new(1000);
        let first = clock.now_ms();
        std::thread::sleep(Duration::from_millis(20));
        assert!(clock.now_ms() - first >= 20_000, "20 ms are 20 s at 1000x");
        assert_eq!(ServerTuning::default().sweep_every(), SERVER_SWEEP_EVERY);
        assert_eq!(
            ServerTuning {
                clock_scale: 10,
                ..ServerTuning::default()
            }
            .sweep_every(),
            Duration::from_secs(1)
        );
    }
}
