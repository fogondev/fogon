//! The run limits do not depend on the guard's turn meter (R7b): the agent here never runs a hook
//! (it ignores `--settings`, as if the hook were absent or disabled) and still goes past its token
//! limit; the runtime cuts the run from the event stream.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code

use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_app::{AgentWiring, Placement, ProductionSetup, build_local_wired, production_runtime};
use fogon_core::work::application::PostMessage;
use fogon_core::work::application::StaticHarnessCatalog;
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Origin, Project, RunStatus, TicketKey};
use fogon_launcher::HostLauncher;

const AGENT: &str = r#"#!/bin/sh
echo '{"type":"system","subtype":"init","session_id":"s1"}'
echo '{"type":"assistant","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"working"}],"usage":{"input_tokens":5000,"output_tokens":5000}},"parent_tool_use_id":null}'
sleep 120
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_run_is_cut_at_its_token_limit_with_no_hook_running() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let agent = root.join("claude");
    std::fs::write(&agent, AGENT).unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut setup = ProductionSetup::new(
        root.clone(),
        Placement::Host(HostLauncher {
            allow_real_provider: true,
            ..HostLauncher::default()
        }),
        1,
    );
    setup.claude.program = agent.display().to_string();
    setup.guard_program = "/bin/sh".to_owned();
    setup.gateway_port = 0;
    let (parts, mut settings) = production_runtime(&setup).unwrap();
    settings.heartbeat_every = Duration::from_millis(100);
    // As production wires it: the project's profile limits reach the run through the prompt pack.
    let wiring = AgentWiring {
        catalog: Arc::new(StaticHarnessCatalog::default()),
        memory_db: None,
        reading_outside: Vec::new(),
    };
    let node = build_local_wired(&root.join("state.db"), parts, settings, &wiring)
        .await
        .unwrap();
    let mut profile = AgentProfile::new("claude-code");
    profile.limits_tokens = Some(100);
    node.control_plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            profile,
        ))
        .await
        .unwrap();
    node.control_plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "Spend".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();

    let key: TicketKey = "FOGO-1".parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let run = loop {
        let runs = node.control_plane.runs(&key).await.unwrap();
        if let Some(run) = runs
            .into_iter()
            .find(|r| matches!(r.status, RunStatus::Succeeded | RunStatus::Failed))
        {
            break run;
        }
        if Instant::now() >= deadline {
            let runs = node.control_plane.runs(&key).await.unwrap();
            let ev = node
                .control_plane
                .run_events(&runs[0].id, 0, 100)
                .await
                .unwrap();
            panic!("never cut: {runs:?} {ev:?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.failure.expect("a failure").code, "limit_exceeded");
    node.stop().await;
}
