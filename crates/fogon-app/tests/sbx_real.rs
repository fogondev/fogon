//! A real turn through Docker Sandboxes on this machine: `RunExecutor` + `LocalLink` + the `sbx`
//! launcher + the Claude Code driver, against the project's existing sandbox. Ignored: it needs
//! `sbx`, the sandbox `fogon-fogon`, and a logged-in `claude` inside it.
//!
//! Run by hand: `cargo test -p fogon-app --test sbx_real -- --ignored --nocapture`.
//! `FOGON_SBX_SANDBOX` names another sandbox, `FOGON_SBX_PROMPT` another prompt.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)] // a manual probe

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_app::{
    ClaudeCodeSetup, LauncherKind, LocalNode, RuntimeSettings, SystemClock, build_local_over,
    claude_code_parts,
};
use fogon_claude_code::ClaudeCodeConfig;
use fogon_core::work::application::PostMessage;
use fogon_core::work::domain::{
    AgentProfile, KeyPrefix, Origin, Project, Run, RunStatus, TicketKey,
};
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::SbxLauncher;
use fogon_launcher::config::SandboxConfig;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs sbx, the sandbox of the project and its Claude login"]
async fn a_real_turn_in_the_project_sandbox() {
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let config = SandboxConfig::load(&home.join(".fogon/sandbox.yaml"), &home).unwrap();
    let sandbox =
        std::env::var("FOGON_SBX_SANDBOX").unwrap_or_else(|_| config.sandbox_name("fogon"));
    let prompt =
        std::env::var("FOGON_SBX_PROMPT").unwrap_or_else(|_| "reply with the word ok".to_owned());
    let root = config.workspaces.join("fogon-r2-runtime");
    let parts = claude_code_parts(ClaudeCodeSetup {
        root,
        repos: std::collections::BTreeMap::new(),
        launcher: LauncherKind::Sbx(SbxLauncher {
            program: "sbx".to_owned(),
            sandbox: sandbox.clone(),
            workspaces: config.workspaces.clone(),
            env_dir: home.join(".fogon/run/exec-env"),
            home: home.clone(),
            env_file: Some(config.env_file.clone()),
            pass_env: config.pass_env.clone(),
        }),
        claude: ClaudeCodeConfig {
            model: Some("haiku".to_owned()),
            ..ClaudeCodeConfig::default()
        },
        git_env: Vec::new(),
    });
    let node = build_local_over(
        Arc::new(InMemoryWorkStore::default()),
        Arc::new(SystemClock),
        parts,
        RuntimeSettings::new("local"),
    );
    node.control_plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    println!("sandbox {sandbox}, prompt {prompt:?}");
    node.control_plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: prompt,
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let key: fogon_core::work::domain::TicketKey = "FOGO-1".parse().unwrap();
    let first = wait_final(&node, &key, 0).await;
    report(&node, &first).await;
    // A second message resumes the session of the first, inside the same sandbox.
    node.control_plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: Some(key.clone()),
            text: "what was the word you replied with? answer with just that word".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let second = wait_final(&node, &key, 1).await;
    report(&node, &second).await;
    node.stop().await;
    assert_eq!(first.status, RunStatus::Succeeded);
    assert_eq!(second.status, RunStatus::Succeeded);
    assert_eq!(first.session_out, second.session_out, "the same session");
}

async fn wait_final(node: &LocalNode, key: &TicketKey, index: usize) -> Run {
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let runs = node.control_plane.runs(key).await.unwrap();
        if let Some(run) = runs.get(index).filter(|run| run.status.is_final()) {
            return run.clone();
        }
        assert!(
            Instant::now() < deadline,
            "the turn took over 5 minutes: {runs:?}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn report(node: &LocalNode, run: &Run) {
    println!("run {:?}, failure {:?}", run.status, run.failure);
    println!("usage {:?}, session {:?}", run.usage, run.session_out);
    for event in node
        .control_plane
        .run_events(&run.id, 0, 1000)
        .await
        .unwrap()
    {
        println!("  #{} {} {}", event.seq, event.kind.as_str(), event.payload);
    }
}
