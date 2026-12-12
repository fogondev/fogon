//! A real turn through Docker Sandboxes on this machine: `RunExecutor` + `LocalLink` + the `sbx`
//! launcher + the Claude Code driver + the work tools, against the project's existing sandbox.
//! The agent calls `get_ticket` and `deliver_result` through `fogon-mcp` and the runtime gateway.
//! Ignored: it needs `sbx`, the sandbox `fogon-fogon`, a logged-in `claude` inside it, a Linux
//! build of `fogon-mcp` at a path the sandbox sees (`FOGON_SBX_MCP`), and a free gateway port
//! the sandbox policy lets through (`FOGON_SBX_GATEWAY_PORT`, 47821 by default:
//! `sbx policy allow network --sandbox fogon-fogon host.docker.internal:47821`).
//!
//! Run by hand: `cargo test -p fogon-app --test sbx_real -- --ignored --nocapture`.
//! `FOGON_SBX_SANDBOX` names another sandbox, `FOGON_SBX_PROMPT` another prompt.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::too_many_lines
)] // a manual probe

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_app::{
    ClaudeCodeSetup, LauncherKind, NotifyWaker, RuntimeSettings, SystemClock, UuidIds,
    claude_code_parts, start_runtime,
};
use fogon_brasa::WorkTools;
use fogon_claude_code::{ClaudeCodeConfig, agent_mcp_config, agent_policy_file, agent_settings};
use fogon_core::factory::application::agent_policy;
use fogon_core::factory::domain::StackCommands;
use fogon_core::work::application::{
    ControlPlane, HarnessPromptSource, NoopEventBus, Ports, PostMessage, RenderedHarness,
    StaticHarnessCatalog,
};
use fogon_core::work::domain::{
    AgentProfile, KeyPrefix, Origin, Project, Run, RunStatus, TicketKey, TicketStatus,
};
use fogon_core::work::runtime::LocalLink;
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::SbxLauncher;
use fogon_launcher::config::SandboxConfig;

const PROMPT: &str = "Call the get_ticket tool, then call the deliver_result tool with \
                      outcome done and a one-line summary of the ticket. Do nothing else.";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs sbx, the sandbox of the project, its Claude login and a Linux fogon-mcp"]
async fn a_real_turn_in_the_project_sandbox() {
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let config = SandboxConfig::load(&home.join(".fogon/sandbox.yaml"), &home).unwrap();
    let sandbox =
        std::env::var("FOGON_SBX_SANDBOX").unwrap_or_else(|_| config.sandbox_name("fogon"));
    let prompt = std::env::var("FOGON_SBX_PROMPT").unwrap_or_else(|_| PROMPT.to_owned());
    let mcp =
        std::env::var("FOGON_SBX_MCP").expect("FOGON_SBX_MCP: a Linux fogon-mcp the sandbox sees");
    let port: u16 = std::env::var("FOGON_SBX_GATEWAY_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(47821);
    let root = config.workspaces.join("fogon-r4-runtime");
    // With `FOGON_SBX_GUARD_DIR` (a directory the sandbox sees, and the Linux `fogon` in
    // /opt/fogon/bin) the turn runs with the guard hook and the turn meter.
    let settings_json = std::env::var("FOGON_SBX_GUARD_DIR").ok().map(|dir| {
        let policy = agent_policy("fogon", &StackCommands::new(Vec::new()));
        let path = PathBuf::from(&dir).join("policy.json");
        std::fs::write(&path, agent_policy_file(&policy, true)).unwrap();
        agent_settings(&policy, "/opt/fogon/bin/fogon", &path.display().to_string())
    });
    let parts = claude_code_parts(ClaudeCodeSetup {
        root,
        repos: BTreeMap::new(),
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
            mcp_config: Some(agent_mcp_config(&mcp)),
            settings: settings_json,
            ..ClaudeCodeConfig::default()
        },
        git_env: Vec::new(),
    })
    .with_gateway(port, true);

    let waker = Arc::new(NotifyWaker::default());
    let catalog = StaticHarnessCatalog(BTreeMap::from([(
        "fogon".to_owned(),
        RenderedHarness {
            system: "You are the agent of the project fogon. Use the fogon tools to read your \
                     ticket and to deliver your result."
                .to_owned(),
            max_tokens: None,
        },
    )]));
    let plane = ControlPlane::new(Ports {
        store: Arc::new(InMemoryWorkStore::default()),
        clock: Arc::new(SystemClock),
        ids: Arc::new(UuidIds),
        bus: Arc::new(NoopEventBus),
        waker: waker.clone(),
        prompts: Arc::new(HarnessPromptSource::new(Arc::new(catalog))),
    });
    let tools = WorkTools::new(plane.clone());
    let link = Arc::new(LocalLink::new(plane.clone(), "local", waker).with_tools(Arc::new(tools)));
    let mut settings = RuntimeSettings::new("local");
    settings.report = Arc::new(|text| println!("runtime: {text}"));
    let handle = start_runtime(link, parts, Arc::new(SystemClock), settings);
    println!("gateway {:?}", handle.gateway_addr());

    plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    println!("sandbox {sandbox}, prompt {prompt:?}");
    plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: prompt,
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let key: TicketKey = "FOGO-1".parse().unwrap();
    let run = wait_final(&plane, &key).await;
    report(&plane, &run).await;
    let ticket = plane.ticket(&key).await.unwrap();
    println!("ticket {:?} result {:?}", ticket.status, ticket.result);
    handle.stop().await;
    assert_eq!(run.status, RunStatus::Succeeded);
    if std::env::var("FOGON_SBX_GUARD_DIR").is_err() {
        assert_eq!(
            ticket.status,
            TicketStatus::Done,
            "delivered with outcome done"
        );
        assert!(ticket.result.is_some(), "the agent delivered a result");
    }
}

async fn wait_final(plane: &ControlPlane, key: &TicketKey) -> Run {
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let runs = plane.runs(key).await.unwrap();
        if let Some(run) = runs.first().filter(|run| run.status.is_final()) {
            return run.clone();
        }
        assert!(
            Instant::now() < deadline,
            "the turn took over 5 minutes: {runs:?}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn report(plane: &ControlPlane, run: &Run) {
    println!("run {:?}, failure {:?}", run.status, run.failure);
    println!("usage {:?}, session {:?}", run.usage, run.session_out);
    for event in plane.run_events(&run.id, 0, 1000).await.unwrap() {
        println!("  #{} {} {}", event.seq, event.kind.as_str(), event.payload);
    }
}
