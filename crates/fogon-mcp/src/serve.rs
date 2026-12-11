//! Start-up of `fogon-mcp serve`: validate the flags, compose Brasa, then speak MCP on stdio.

use std::path::PathBuf;
use std::sync::Arc;

use brasa_core::Brasa;
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::domain::Policy;
use brasa_mcp::{BrasaServer, Identity, Settings as ServerSettings};
use brasa_sqlite::SqliteStore;
use fogon_brasa::{Connect, EnvRun, FogonHost, RunAccess, RunPorts, Runs, project_identity};
use fogon_multica::{MulticaOrchestrator, Timeouts};
use rmcp::ServiceExt;

use crate::ServeArgs;
use crate::problems::Reporter;
use crate::server::FogonServer;

/// The name agents and their MCP configuration know the server by.
const SERVER_NAME: &str = "fogon-memory";

/// Why the server did not run.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// A flag is invalid: exit 2 before speaking MCP.
    Usage(String),
    /// The server failed while running: exit 1.
    Runtime(String),
}

impl Failure {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Usage(m) | Self::Runtime(m) => m,
        }
    }

    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Runtime(_) => 1,
        }
    }
}

/// The validated command line.
#[derive(Debug)]
pub(crate) struct Settings {
    /// Space (the project), the shared project profile and agent.
    pub(crate) identity: Identity,
    /// Whether the agent reads text from outside the workspace (D67): decided by its policy.
    pub(crate) network: bool,
    pub(crate) db: PathBuf,
    /// The project's name (the space), for the problem reports.
    pub(crate) project: String,
    pub(crate) state_db: Option<PathBuf>,
    pub(crate) budget: usize,
}

/// Checks every flag; nothing is read from the environment here.
pub(crate) fn validate(args: &ServeArgs) -> Result<Settings, Failure> {
    let identity = project_identity(&args.project, &args.agent)
        .map_err(|e| Failure::Usage(format!("--project or --agent: {e}")))?;
    let parent = args
        .db
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    if !parent.is_dir() {
        return Err(Failure::Usage(format!(
            "--db {}: its directory does not exist",
            args.db.display()
        )));
    }
    Ok(Settings {
        identity,
        network: args.network,
        db: args.db.clone(),
        project: args.project.clone(),
        state_db: args.state_db.clone(),
        budget: usize::try_from(args.budget).unwrap_or(usize::MAX),
    })
}

/// Reads the run's issue with the run's own credential (D66).
fn connect() -> Connect {
    Arc::new(|run: &RunAccess| {
        let multica = MulticaOrchestrator::for_run(
            &run.server_url,
            run.token.expose(),
            &run.workspace_id,
            Timeouts::default(),
        )
        .map_err(|e| format!("the orchestrator cannot be reached: {e}"))?;
        Ok(Arc::new(multica) as Arc<dyn RunPorts>)
    })
}

/// Brasa as Fogón composes it for one agent.
pub(crate) type Memory = Brasa<SqliteStore, NoEvidence, SystemClock>;

/// Brasa over the database, with no evidence of outcomes yet, and the host of the agent's runs.
pub(crate) async fn compose(settings: Settings) -> Result<(Memory, FogonHost), Failure> {
    let store = SqliteStore::open(&settings.db)
        .await
        .map_err(|e| Failure::Runtime(format!("{}: {e}", settings.db.display())))?;
    let runs = Runs::new(Arc::new(EnvRun), connect());
    let memory = Brasa::new(store, NoEvidence, SystemClock, Policy::default());
    let host = FogonHost::new(settings.identity, runs).reading_outside(settings.network);
    Ok((memory, host))
}

/// Validates the flags and serves MCP on stdin and stdout until the client closes them.
pub(crate) fn run(args: &ServeArgs) -> Result<(), Failure> {
    let settings = validate(args)?;
    // I/O for the calls to Multica (D66); the process still never listens (FOGO-58, AC 26).
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| Failure::Runtime(format!("runtime: {e}")))?;
    runtime.block_on(async {
        let budget_tokens = settings.budget;
        let reporter = Reporter::new(&settings.project, settings.state_db.clone());
        let (memory, host) = compose(settings).await?;
        let server = BrasaServer::new(
            Arc::new(memory),
            Arc::new(host),
            ServerSettings {
                name: SERVER_NAME.to_owned(),
                budget_tokens,
            },
        );
        let server = FogonServer::new(server, reporter);
        let running = server
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| Failure::Runtime(format!("start: {e}")))?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| Failure::Runtime(format!("serve: {e}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fogon_brasa::PROJECT_PROFILE;

    fn args(project: &str, agent: &str, network: bool) -> ServeArgs {
        ServeArgs {
            project: project.to_owned(),
            agent: agent.to_owned(),
            db: std::env::temp_dir().join("memory.db"),
            state_db: None,
            network,
            budget: 6_000,
        }
    }

    #[test]
    fn the_space_is_the_project_and_the_network_flag_comes_from_the_policy() {
        let off = validate(&args("fogon", "fogon", false)).unwrap();
        assert_eq!(off.identity.space.as_str(), "fogon");
        assert_eq!(off.identity.profile.as_str(), PROJECT_PROFILE);
        assert!(!off.network);
        // D67: a project agent whose policy has network is the one that reads outside text.
        let on = validate(&args("fogon", "fogon", true)).unwrap();
        assert!(on.network);
        assert_eq!(on.identity.space, off.identity.space);
        // Another project does not share the memory key.
        let third = validate(&args("other", "other", false)).unwrap();
        assert_ne!(third.identity.space, off.identity.space);
    }

    #[test]
    fn a_bad_project_or_agent_is_a_usage_failure() {
        for bad in [
            args("Bad Project", "fogon", false),
            args("fogon", "Bad Agent", false),
        ] {
            assert_eq!(validate(&bad).unwrap_err().exit_code(), 2);
        }
    }
}
