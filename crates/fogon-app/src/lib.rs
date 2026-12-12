//! Composition (D125): the wiring of the orchestrator and of the runtime. A library of the
//! entry-points layer: it may depend on the core and on every adapter, and only `fogon-cli` and
//! `fogon-daemon` may depend on it. It holds no rule of its own.
//!
//! R1 wired the control plane over `SqliteWorkStore`, the system clock and UUID v7 ids. R2 adds the
//! runtime side: `runtime` is the claim loop, the heartbeat and the per-run loop over a
//! `RuntimeLink`, and `local` is the all-in-one `build_local` that joins the control plane and a
//! runtime in memory. R3 adds the HTTP server (`orchestrator`) and the remote runtime (`build_remote_runtime`).

mod local;
mod production;
mod runtime;

pub use local::{
    LocalBus, LocalControl, LocalNode, NotifyWaker, SWEEP_EVERY, build_local, build_local_over,
    build_local_wired, open_local_config,
};
pub use production::{
    Placement, ProductionError, ProductionSetup, parse_bridge_gateway, production_runtime,
    production_runtime_with,
};
pub use runtime::{
    ClaudeCodeSetup, LauncherKind, ProfileDriver, RuntimeHandle, RuntimeParts, RuntimeSettings,
    build_remote_runtime, claude_code_parts, register_runtime, start_runtime,
};

mod orchestrator;

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::work::application::{
    Clock, ControlPlane, EmptyPromptSource, IdSource, NoPullStats, NoopEventBus, NoopQueueWaker,
    Ports, PullStats, WorkError,
};
use fogon_sqlite::SqliteWorkStore;
use uuid::Uuid;

pub use orchestrator::{
    AgentWiring, OrchestratorServer, SERVER_SWEEP_EVERY, ScaledClock, ServerTuning,
    build_orchestrator_server, build_orchestrator_server_for_agents,
    build_orchestrator_server_tuned,
};

/// The wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        i64::try_from(since).unwrap_or(i64::MAX)
    }
}

/// Time-ordered UUID v7 ids (ADR 0004).
#[derive(Debug, Clone, Copy, Default)]
pub struct UuidIds;

impl IdSource for UuidIds {
    fn next_id(&self) -> String {
        Uuid::now_v7().to_string()
    }
}

/// The orchestrator as one process hosts it.
#[derive(Clone)]
pub struct Orchestrator {
    /// The use cases of the control plane.
    pub control_plane: ControlPlane,
}

/// Builds the orchestrator over the SQLite state database at `state_path` (created and migrated
/// when missing). The event bus, the queue waker and the prompt source are the do-nothing ones
/// until the stages that fill them (R2 to R4).
///
/// # Errors
/// [`WorkError::Unavailable`] when the database cannot be opened.
pub async fn build_orchestrator(state_path: &Path) -> Result<Orchestrator, WorkError> {
    let store = SqliteWorkStore::open(state_path).await?;
    let control_plane = control_plane(Ports {
        store: Arc::new(store),
        clock: Arc::new(SystemClock),
        ids: Arc::new(UuidIds),
        bus: Arc::new(NoopEventBus),
        waker: Arc::new(NoopQueueWaker),
        prompts: Arc::new(EmptyPromptSource),
    });
    Ok(Orchestrator { control_plane })
}

/// A control plane with the agent templates Fogón ships (T2.3, S12): every plane the app builds
/// goes through here, so creating an agent without a template always finds the generic one.
///
/// It also reads the size of a pull request through the `gh` of this process (S8, T4.3), so the
/// `pr` guardrails can be checked when a run links one. Without a usable `gh` the plane keeps
/// [`NoPullStats`]: a project with `pr` rules then links nothing, one without them is unaffected.
pub(crate) fn control_plane(ports: fogon_core::work::application::Ports) -> ControlPlane {
    let gh = fogon_host_runtime::CliProbe::from_process().gh_path();
    ControlPlane::new(ports)
        .with_templates(Arc::new(fogon_yaml::EmbeddedAgentTemplates))
        .with_pull_stats(pull_stats(gh))
}

/// The reader of pull request sizes over the `gh` at `gh`, or the one that refuses every read.
fn pull_stats(gh: Option<std::path::PathBuf>) -> Arc<dyn PullStats> {
    match gh.and_then(|path| fogon_github::GhForge::new(path).ok()) {
        Some(forge) => Arc::new(forge),
        None => Arc::new(NoPullStats),
    }
}

#[cfg(test)]
mod tests {
    use fogon_core::work::application::{PostMessage, WorkStore as _};
    use fogon_core::work::domain::{
        AgentProfile, ClaimRequest, KeyPrefix, Origin, Project, TicketStatus,
    };

    use super::*;

    /// With no `gh` the plane's pull request reader refuses (a project with `pr` rules links
    /// nothing); with one, it reads the pull request through it.
    #[tokio::test]
    async fn the_pull_request_reader_is_gh_when_there_is_one_and_refuses_when_there_is_not() {
        use std::os::unix::fs::PermissionsExt as _;
        let url = "https://github.com/o/r/pull/7";
        assert!(pull_stats(None).change_of(url).await.is_err());
        let dir = tempfile::tempdir().expect("tempdir");
        let gh = dir.path().join("gh");
        std::fs::write(
            &gh,
            "#!/bin/sh\ncase \"$4\" in\n*/files*) echo '[{\"filename\":\"a.rs\"}]';;\n*) echo '{\"additions\":3,\"deletions\":4,\"changed_files\":1}';;\nesac\n",
        )
        .expect("write");
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let change = pull_stats(Some(gh)).change_of(url).await.expect("read");
        assert_eq!((change.additions, change.deletions), (3, 4));
        assert_eq!(change.files, ["a.rs"]);
        assert!(
            pull_stats(Some("relative/gh".into()))
                .change_of(url)
                .await
                .is_err()
        );
    }

    /// The app's control plane ships the bundled templates: an agent made without one is made
    /// from the generic template (S12).
    #[tokio::test]
    async fn the_wired_orchestrator_makes_an_agent_from_the_generic_template() {
        use fogon_core::work::application::AgentOverrides;
        use fogon_core::work::domain::{AgentName, WorkspaceName};
        let dir = tempfile::tempdir().expect("tempdir");
        let orchestrator = build_orchestrator(&dir.path().join("state.db"))
            .await
            .expect("build");
        let plane = &orchestrator.control_plane;
        let agent = plane
            .create_agent(
                &WorkspaceName::default(),
                AgentName::new("helper").expect("name"),
                None,
                AgentOverrides::default(),
            )
            .await
            .expect("an agent from the generic template");
        assert_eq!(agent.template.as_deref(), Some("generic"));
        assert!(
            agent.instructions.contains("Never merge"),
            "{}",
            agent.instructions
        );
        let names: Vec<String> = plane
            .agent_templates()
            .into_iter()
            .map(|template| template.name)
            .collect();
        assert!(names.contains(&"generic".to_owned()), "{names:?}");
    }

    #[tokio::test]
    async fn the_wired_orchestrator_takes_a_message_to_a_claimed_run() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.db");
        let orchestrator = build_orchestrator(&path).await.expect("build");
        let plane = &orchestrator.control_plane;
        let prefix = KeyPrefix::new("FOGO").expect("prefix");
        let project = Project::new("fogon", prefix, AgentProfile::new("claude-code"));
        plane.apply_project(project).await.expect("project");

        let posted = plane
            .post_message(PostMessage {
                project: "fogon".to_owned(),
                ticket: None,
                text: "hello".to_owned(),
                submission_id: Some("s-1".to_owned()),
                origin: Origin::Chat,
            })
            .await
            .expect("post");
        assert_eq!(posted.ticket.key.to_string(), "FOGO-1");

        let request = ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: false,
        };
        let task = plane
            .claim_once(&request)
            .await
            .expect("claim")
            .expect("a task");
        assert_eq!(task.ticket.status, TicketStatus::InProgress);
        assert_eq!(task.messages.len(), 1);
        assert_eq!(task.run.id, posted.run.expect("run").id);
    }

    #[tokio::test]
    async fn the_work_survives_reopening_the_database() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.db");
        let first = build_orchestrator(&path).await.expect("build");
        let prefix = KeyPrefix::new("FOGO").expect("prefix");
        let project = Project::new("fogon", prefix, AgentProfile::new("claude-code"));
        first
            .control_plane
            .apply_project(project)
            .await
            .expect("project");
        drop(first);
        let again = SqliteWorkStore::open(&path).await.expect("reopen");
        assert_eq!(again.projects().await.expect("projects").len(), 1);
    }
}
