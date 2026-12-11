//! The orchestrator as a server: the control plane and the auth service over one SQLite database,
//! the HTTP API on top, and the loop that sweeps expired leases.

use std::future::Future;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_core::work::application::{
    AuthError, AuthService, Clock, ControlPlane, EmptyPromptSource, NoTools, Ports, TokenKind,
    ToolHost, WorkError,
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
}

impl Default for ServerTuning {
    fn default() -> Self {
        Self { clock_scale: 1 }
    }
}

impl ServerTuning {
    fn sweep_every(self) -> Duration {
        SERVER_SWEEP_EVERY / self.clock_scale.max(1)
    }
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
    let store = Arc::new(SqliteWorkStore::open(state_path).await?);
    let hub = Arc::new(EventHub::new().map_err(WorkError::Unavailable)?);
    let waker = Arc::new(TokioWaker::default());
    let clock: Arc<dyn Clock> = if tuning.clock_scale > 1 {
        Arc::new(ScaledClock::new(tuning.clock_scale))
    } else {
        Arc::new(SystemClock)
    };
    let ids = Arc::new(UuidIds);
    let control_plane = ControlPlane::new(Ports {
        store: store.clone(),
        clock: clock.clone(),
        ids: ids.clone(),
        bus: hub.clone(),
        waker: waker.clone(),
        prompts: Arc::new(EmptyPromptSource),
    });
    let auth = AuthService::new(store, Arc::new(Sha256Tokens), clock, ids);
    let api = OrchestratorApi::new(control_plane.clone(), auth.clone(), waker, hub.clone())
        .with_tools(tools.unwrap_or_else(|| Arc::new(NoTools)));
    Ok(OrchestratorServer {
        control_plane,
        auth,
        hub,
        api,
        sweep_every: tuning.sweep_every(),
    })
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
        let hub = self.hub.clone();
        let result = axum::serve(listener, self.router())
            .with_graceful_shutdown(async move {
                shutdown.await;
                hub.stop();
            })
            .await;
        sweeper.abort();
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
            ServerTuning { clock_scale: 10 }.sweep_every(),
            Duration::from_secs(1)
        );
    }
}
