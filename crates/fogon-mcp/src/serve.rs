//! Start-up of `fogon-mcp serve`: validate the flags, compose Brasa, then speak MCP on stdio.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use brasa_core::Brasa;
use brasa_core::application::ports::SystemClock;
use brasa_core::domain::{Policy, ProfileId};
use brasa_mcp::{BrasaServer, Identity, Settings as ServerSettings};
use brasa_sqlite::SqliteStore;
use fogon_brasa::{
    Connect, EnvRun, FogonHost, GateEvidence, RunAccess, RunPorts, Runs, project_identity,
};
use fogon_multica::{MulticaOrchestrator, Timeouts};
use rmcp::ServiceExt;

use crate::ServeArgs;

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
    /// The role of the agent, only for the outside-reading check (D67).
    pub(crate) role: String,
    pub(crate) db: PathBuf,
    pub(crate) outside: BTreeSet<String>,
    pub(crate) budget: usize,
}

/// Checks every flag; nothing is read from the environment here.
pub(crate) fn validate(args: &ServeArgs) -> Result<Settings, Failure> {
    let identity = project_identity(&args.project, &args.agent)
        .map_err(|e| Failure::Usage(format!("--project or --agent: {e}")))?;
    ProfileId::new(args.role.as_str()).map_err(|e| Failure::Usage(format!("--role: {e}")))?;
    let mut outside = BTreeSet::new();
    for role in &args.outside_roles {
        let role = ProfileId::new(role.as_str())
            .map_err(|e| Failure::Usage(format!("--outside-role {role}: {e}")))?;
        outside.insert(role.as_str().to_owned());
    }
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
        role: args.role.clone(),
        db: args.db.clone(),
        outside,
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
pub(crate) type Memory = Brasa<SqliteStore, GateEvidence, SystemClock>;

/// Brasa over the database, with gate verdicts as evidence, and the host of the agent's runs.
pub(crate) async fn compose(settings: Settings) -> Result<(Memory, FogonHost), Failure> {
    let store = SqliteStore::open(&settings.db)
        .await
        .map_err(|e| Failure::Runtime(format!("{}: {e}", settings.db.display())))?;
    let runs = Runs::new(Arc::new(EnvRun), connect());
    let memory = Brasa::new(
        store,
        GateEvidence::new(runs.clone()),
        SystemClock,
        Policy::default(),
    );
    let host =
        FogonHost::new(settings.identity, runs).reading_outside(&settings.role, settings.outside);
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
        let (memory, host) = compose(settings).await?;
        let server = BrasaServer::new(
            Arc::new(memory),
            Arc::new(host),
            ServerSettings {
                name: SERVER_NAME.to_owned(),
                budget_tokens,
            },
        );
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

    fn args(project: &str, role: &str, outside: &[&str]) -> ServeArgs {
        ServeArgs {
            project: project.to_owned(),
            role: role.to_owned(),
            agent: "arch-1".to_owned(),
            db: std::env::temp_dir().join("memory.db"),
            outside_roles: outside.iter().map(|r| (*r).to_owned()).collect(),
            budget: 6_000,
        }
    }

    #[test]
    fn the_space_is_the_project_and_the_role_is_not_the_profile() {
        let settings = validate(&args("fogon", "ciso", &["qa", "qa"])).unwrap();
        assert_eq!(settings.identity.space.as_str(), "fogon");
        assert_eq!(settings.identity.profile.as_str(), PROJECT_PROFILE);
        assert_eq!(settings.outside, BTreeSet::from(["qa".to_owned()]));
        // Another role of the same project gets the same memory key.
        let other = validate(&args("fogon", "architect", &[])).unwrap();
        assert_eq!(other.identity.space, settings.identity.space);
        assert_eq!(other.identity.profile, settings.identity.profile);
        // Another project does not.
        let third = validate(&args("other", "ciso", &[])).unwrap();
        assert_ne!(third.identity.space, settings.identity.space);
    }

    #[test]
    fn a_bad_project_or_role_is_a_usage_failure() {
        for bad in [
            args("Bad Project", "ciso", &[]),
            args("fogon", "Bad Role", &[]),
        ] {
            assert_eq!(validate(&bad).unwrap_err().exit_code(), 2);
        }
    }
}
