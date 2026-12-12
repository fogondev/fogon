//! What the unit tests of the daemon share: a local orchestrator with no agent in it, and the
//! hands of a runtime to claim a run, report its events and close it.

use std::sync::Arc;

use fogon_app::{
    ClaudeCodeSetup, LauncherKind, LocalControl, LocalNode, RuntimeSettings, SystemClock,
    build_local_over, claude_code_parts,
};
use fogon_claude_code::ClaudeCodeConfig;
use fogon_core::chat::control::ControlApi;
use fogon_core::work::application::{Completion, RunTask};
use fogon_core::work::domain::{
    AgentProfile, ClaimRequest, EventKind, KeyPrefix, Project, RunEvent, RunId, RunUsage,
    TicketResult,
};
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::HostLauncher;

/// The runtime the tests act as.
const RUNTIME: &str = "test-runtime";

/// A local orchestrator whose own runtime claims nothing, so the test is the runtime.
pub(crate) struct Rig {
    pub(crate) node: LocalNode,
    _dir: tempfile::TempDir,
}

impl Rig {
    pub(crate) async fn new(projects: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let parts = claude_code_parts(ClaudeCodeSetup {
            root: dir.path().join("runtime"),
            repos: std::collections::BTreeMap::new(),
            launcher: LauncherKind::Host(HostLauncher::default()),
            claude: ClaudeCodeConfig::default(),
            git_env: Vec::new(),
        });
        let mut settings = RuntimeSettings::new("local");
        settings.providers.clear();
        let node = build_local_over(
            Arc::new(InMemoryWorkStore::default()),
            Arc::new(SystemClock),
            parts,
            settings,
        );
        for (name, prefix) in projects {
            node.control
                .apply_project(Project::new(
                    name,
                    KeyPrefix::new(prefix).unwrap(),
                    AgentProfile::new("claude-code"),
                ))
                .await
                .unwrap();
        }
        Self { node, _dir: dir }
    }

    pub(crate) fn control(&self) -> Arc<dyn ControlApi> {
        Arc::new(self.node.control.clone())
    }

    pub(crate) fn local(&self) -> &LocalControl {
        &self.node.control
    }

    /// Claims the next run and starts it.
    pub(crate) async fn claim(&self) -> RunTask {
        let task = self
            .node
            .control_plane
            .claim_once(&ClaimRequest {
                runtime: RUNTIME.to_owned(),
                free_slots: 1,
                providers: vec!["claude-code".to_owned()],
                labels: Vec::new(),
                talk: false,
            })
            .await
            .unwrap()
            .expect("a run to claim");
        self.node
            .control_plane
            .start(&task.run.id, RUNTIME)
            .await
            .unwrap();
        task
    }

    /// Reports `events` (kind, payload) of `run`, numbering them after the ones already sent.
    pub(crate) async fn report(&self, run: &RunId, first: u64, events: &[(EventKind, &str)]) {
        let batch: Vec<RunEvent> = events
            .iter()
            .zip(first..)
            .map(|((kind, payload), seq)| RunEvent {
                run: run.clone(),
                seq,
                at: 1_000 + i64::try_from(seq).unwrap(),
                kind: *kind,
                payload: (*payload).to_owned(),
                truncated: false,
            })
            .collect();
        self.node
            .control_plane
            .append_events(run, RUNTIME, &batch)
            .await
            .unwrap();
    }

    /// Closes `run` as succeeded with the tokens it used and the pull requests it opened.
    pub(crate) async fn succeed(&self, run: &RunId, tokens: (u64, u64), prs: &[&str]) {
        let mut completion = Completion::succeeded();
        completion.outcome.usage = RunUsage {
            input_tokens: tokens.0,
            output_tokens: tokens.1,
            ..RunUsage::default()
        };
        completion.result = Some(TicketResult {
            summary: "done".to_owned(),
            pull_requests: prs.iter().map(|url| (*url).to_owned()).collect(),
        });
        self.node
            .control_plane
            .complete(run, RUNTIME, completion)
            .await
            .unwrap();
    }
}
