//! The orchestrator as a server: the control plane and the auth service over one SQLite database,
//! the HTTP API on top, and the loop that sweeps expired leases.

use std::future::Future;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use fogon_core::work::application::{
    AuthError, AuthService, ControlPlane, EmptyPromptSource, NoTools, Ports, TokenKind, ToolHost,
    WorkError,
};
use fogon_orchestrator_http::{EventHub, OrchestratorApi, Sha256Tokens, TokioWaker};
use fogon_sqlite::SqliteWorkStore;
use tokio::net::TcpListener;

use crate::{SystemClock, UuidIds};

/// How often the expired leases are looked for.
pub const SERVER_SWEEP_EVERY: Duration = Duration::from_secs(10);

/// A built orchestrator server, not yet listening.
#[derive(Clone)]
pub struct OrchestratorServer {
    /// The use cases.
    pub control_plane: ControlPlane,
    /// Tokens and the runtime registry.
    pub auth: AuthService,
    hub: Arc<EventHub>,
    api: OrchestratorApi,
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
    let store = Arc::new(SqliteWorkStore::open(state_path).await?);
    let hub = Arc::new(EventHub::new().map_err(WorkError::Unavailable)?);
    let waker = Arc::new(TokioWaker::default());
    let clock = Arc::new(SystemClock);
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

    /// Serves until `shutdown` resolves: the HTTP API plus the lease sweep every [`SERVER_SWEEP_EVERY`].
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
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(SERVER_SWEEP_EVERY);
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
