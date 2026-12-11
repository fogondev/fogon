//! The agent's work tools end to end (R4): the provider emulator starts `fogon-mcp` from the
//! `--mcp-config` of its turn and calls every tool; each call goes `fogon-mcp` -> runtime gateway
//! (with the run's secret) -> `RuntimeLink::tool` -> `ToolHost` -> control plane and Brasa. Local
//! mode (in-process link) and remote mode (the orchestrator's HTTP API) are the same loop.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)] // test code

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use brasa_core::Brasa;
use brasa_core::application::ports::{NoEvidence, SystemClock as BrasaClock};
use brasa_core::domain::Policy;
use brasa_sqlite::SqliteStore;
use fogon_app::{
    AgentWiring, ClaudeCodeSetup, LauncherKind, NotifyWaker, RuntimeHandle, RuntimeSettings,
    SystemClock, UuidIds, build_orchestrator_server_for_agents, build_remote_runtime,
    claude_code_parts, register_runtime, start_runtime,
};
use fogon_brasa::{BrasaTools, WorkTools};
use fogon_claude_code::{ClaudeCodeConfig, agent_mcp_config};
use fogon_core::work::application::{
    ControlPlane, HarnessPromptSource, MemoryPacks, NoopEventBus, Ports, PostMessage,
    RenderedHarness, StaticHarnessCatalog,
};
use fogon_core::work::domain::{
    AgentProfile, EventKind, KeyPrefix, Origin, Project, Run, RunStatus, Ticket, TicketKey,
    TicketStatus,
};
use fogon_core::work::runtime::LocalLink;
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::HostLauncher;
use fogon_orchestrator_client::{RuntimeSpec, UserClient};
use serde_json::{Value, json};

const SYSTEM: &str = "You are the fogon agent. SYSTEM-MARKER";

fn binary(name: &str, package: &str) -> PathBuf {
    let find = || {
        let exe = std::env::current_exe().expect("test executable");
        exe.ancestors()
            .map(|dir| dir.join(name))
            .find(|bin| bin.is_file())
    };
    find().unwrap_or_else(|| {
        let built = std::process::Command::new("cargo")
            .args(["build", "-p", package])
            .status()
            .expect("cargo");
        assert!(built.success());
        find().expect("the binary is built")
    })
}

fn line(value: &Value) -> String {
    format!("{value}\n")
}

/// What the emulated agent prints: it reports a problem and delivers, as the tool calls the MCP
/// exchange made for real.
fn stream() -> String {
    let call = |id: &str, name: &str, input: &Value| {
        line(
            &json!({"type":"assistant","message":{"id":format!("msg_{id}"),"role":"assistant",
            "content":[{"type":"tool_use","id":id,"name":name,"input":input}],
            "usage":{"input_tokens":10,"output_tokens":3}},"parent_tool_use_id":null}),
        )
    };
    [
        line(&json!({"type":"system","subtype":"init","session_id":"s-1"})),
        call(
            "t1",
            "mcp__fogon__report_problem",
            &json!({"kind":"tool_failure","summary":"the build is red"}),
        ),
        call(
            "t2",
            "mcp__fogon__deliver_result",
            &json!({"outcome":"review","summary":"opened the PR",
                    "pull_requests":["https://github.com/o/r/pull/7"]}),
        ),
        line(
            &json!({"type":"result","subtype":"success","is_error":false,"result":"done",
            "session_id":"s-1","usage":{"input_tokens":30,"output_tokens":17}}),
        ),
    ]
    .concat()
}

struct Scene {
    dir: tempfile::TempDir,
    parts: fogon_app::RuntimeParts,
    settings: RuntimeSettings,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let bin = root.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::os::unix::fs::symlink(
        binary("fogon-provider-emulator", "fogon-provider-emulator"),
        bin.join("claude"),
    )
    .unwrap();
    let mcp = binary("fogon-mcp", "fogon-mcp");
    let calls = json!([
        {"tool":"get_ticket","arguments":{}},
        {"tool":"report_problem","arguments":{"kind":"tool_failure","summary":"the build is red"}},
        {"tool":"link_pr","arguments":{"url":"https://github.com/o/r/pull/7"}},
        {"tool":"remember","arguments":{"task":"FOGO-1","text":"the build lives in make ci"}},
        {"tool":"recall","arguments":{"task":"FOGO-1","query":"make ci"}},
        {"tool":"rm_rf","arguments":{}},
        {"tool":"deliver_result","arguments":{"outcome":"review","summary":"opened the PR",
            "pull_requests":["https://github.com/o/r/pull/7"],
            "reflection":"run make ci before pushing"}}
    ]);
    let script = root.join("script.json");
    std::fs::write(
        &script,
        json!({"version":1,"log":root.join("emulator.log"),"rules":[
            {"args_contain":["--mcp-config"],"mcp_calls":calls,"stdout":stream(),"exit":0}
        ]})
        .to_string(),
    )
    .unwrap();
    let mut settings = RuntimeSettings::new("local");
    settings.heartbeat_every = Duration::from_millis(100);
    let parts = claude_code_parts(ClaudeCodeSetup {
        root: root.join("runtime"),
        repos: BTreeMap::new(),
        launcher: LauncherKind::Host(HostLauncher {
            extra_env: vec![(
                "FOGON_PROVIDER_EMULATOR_SCRIPT".to_owned(),
                script.display().to_string(),
            )],
            ..HostLauncher::default()
        }),
        claude: ClaudeCodeConfig {
            program: bin.join("claude").display().to_string(),
            mcp_config: Some(agent_mcp_config(&mcp.display().to_string())),
            mcp_config_dir: Some(root.join("private")),
            allow_unguarded: true,
            ..ClaudeCodeConfig::default()
        },
        git_env: Vec::new(),
    })
    .with_gateway(0, false);
    Scene {
        dir,
        parts,
        settings,
    }
}

impl Scene {
    /// The lines the emulator logged: one per invocation, then its MCP exchange.
    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join("emulator.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

fn harness() -> Arc<StaticHarnessCatalog> {
    Arc::new(StaticHarnessCatalog(BTreeMap::from([(
        "fogon".to_owned(),
        RenderedHarness {
            system: SYSTEM.to_owned(),
            max_tokens: None,
        },
    )])))
}

async fn brasa() -> Arc<BrasaTools> {
    let store = SqliteStore::open_in_memory().await.unwrap();
    Arc::new(BrasaTools::new(Arc::new(Brasa::new(
        store,
        NoEvidence,
        BrasaClock,
        Policy::default(),
    ))))
}

async fn eventually<F, Fut, T>(what: &str, mut probe: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(found) = probe().await {
            return found;
        }
        assert!(Instant::now() < until, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn mcp_results(log: &[Value]) -> BTreeMap<String, (bool, String)> {
    log.iter()
        .filter_map(|l| {
            Some((
                l.get("mcp_call")?.as_str()?.to_owned(),
                (
                    l["is_error"].as_bool().unwrap(),
                    l["text"].as_str().unwrap().to_owned(),
                ),
            ))
        })
        .collect()
}

/// What every mode asserts once the ticket is delivered.
fn assert_delivery(scene: &Scene, ticket: &Ticket, run: &Run, events: &[(EventKind, String)]) {
    // The ticket moved by the agent's own delivery, with its result and the linked PR once.
    assert_eq!(ticket.status, TicketStatus::InReview, "{ticket:?}");
    let result = ticket.result.as_ref().expect("a result");
    assert_eq!(result.summary, "opened the PR");
    assert_eq!(result.pull_requests, ["https://github.com/o/r/pull/7"]);
    assert_eq!(run.status, RunStatus::Succeeded);

    let log = scene.log();
    // The tools the agent saw: the work tools and the memory tools, nothing else.
    let tools: Vec<&str> = log
        .iter()
        .find_map(|l| l.get("mcp_tools"))
        .expect("tools/list")
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    for wanted in [
        "get_ticket",
        "deliver_result",
        "report_problem",
        "link_pr",
        "remember",
        "recall",
    ] {
        assert!(tools.contains(&wanted), "{wanted} is missing: {tools:?}");
    }
    assert!(!log.iter().any(|l| l.get("mcp_error").is_some()), "{log:?}");
    let results = mcp_results(&log);
    let ticket_json: Value = serde_json::from_str(&results["get_ticket"].1).unwrap();
    assert_eq!(ticket_json["key"], "FOGO-1");
    assert_eq!(ticket_json["project"], "fogon");
    assert_eq!(ticket_json["title"], "fix the login");
    assert_eq!(ticket_json["messages"][0]["text"], "fix the login");
    for tool in [
        "report_problem",
        "link_pr",
        "remember",
        "recall",
        "deliver_result",
    ] {
        assert!(!results[tool].0, "{tool}: {}", results[tool].1);
    }
    assert!(
        results["recall"].1.contains("make ci"),
        "{}",
        results["recall"].1
    );
    // A tool nobody offers is an error and reaches nothing.
    assert!(results["rm_rf"].0, "{}", results["rm_rf"].1);

    // The own prompt: the harness, the tools, no platform CLAUDE.md, no Multica.
    let first = &log[0];
    let args = first["args"].as_array().unwrap();
    let args: Vec<&str> = args.iter().map(|a| a.as_str().unwrap()).collect();
    assert!(args.iter().any(|a| a.contains("SYSTEM-MARKER")), "{args:?}");
    assert!(args.iter().any(|a| a.contains("deliver_result")));
    assert!(!args.iter().any(|a| a.to_lowercase().contains("multica")));
    // The agent's environment: the run's variables and nothing of Multica.
    let names: Vec<&str> = first["orchestration_env"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "FOGON_GATEWAY_URL",
            "FOGON_PROJECT",
            "FOGON_PROVIDER_EMULATOR_SCRIPT",
            "FOGON_RUN_ID",
            "FOGON_TICKET"
        ],
        "the agent's environment holds no run secret"
    );
    // Its MCP server still got the secret (every tool above went through the gateway) from a
    // private file that the end of the run removed; the command line names the file, not it.
    assert!(
        args.iter().any(|a| a.contains("fogon-run-mcp-")),
        "{args:?}"
    );
    assert!(!args.iter().any(|a| a.contains("FOGON_RUN_SECRET")));
    let private = scene.dir.path().canonicalize().unwrap().join("private");
    let left: Vec<_> = std::fs::read_dir(&private)
        .expect("the private directory exists")
        .collect();
    assert!(left.is_empty(), "the run's configuration was not removed");
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(&private).unwrap().permissions()
        ) & 0o777,
        0o700
    );

    // The run's events: the problem and the result come from the agent's own calls.
    let kinds: Vec<EventKind> = events.iter().map(|(k, _)| *k).collect();
    assert!(kinds.contains(&EventKind::Problem), "{kinds:?}");
    assert!(kinds.contains(&EventKind::Result), "{kinds:?}");
    let problem = events
        .iter()
        .find(|(k, _)| *k == EventKind::Problem)
        .unwrap();
    assert!(problem.1.contains("the build is red"));
}

#[tokio::test(flavor = "multi_thread")]
async fn local_mode_every_tool_goes_through_mcp_gateway_link_and_tool_host() {
    let scene = scene();
    let store = Arc::new(InMemoryWorkStore::default());
    let memory = brasa().await;
    let waker = Arc::new(NotifyWaker::default());
    let plane = ControlPlane::new(Ports {
        store,
        clock: Arc::new(SystemClock),
        ids: Arc::new(UuidIds),
        bus: Arc::new(NoopEventBus),
        waker: waker.clone(),
        prompts: Arc::new(
            HarnessPromptSource::new(harness()).with_memory(memory.clone() as Arc<dyn MemoryPacks>),
        ),
    });
    let tools = WorkTools::new(plane.clone()).with_memory(memory);
    let link = Arc::new(LocalLink::new(plane.clone(), "local", waker).with_tools(Arc::new(tools)));
    let handle: RuntimeHandle = start_runtime(
        link,
        scene.parts.clone(),
        Arc::new(SystemClock),
        scene.settings.clone(),
    );
    assert!(
        handle.gateway_addr().is_some(),
        "the runtime serves a gateway"
    );
    plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "fix the login".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let key: TicketKey = "FOGO-1".parse().unwrap();
    let ticket = eventually("the delivery", || async {
        let ticket = plane.ticket(&key).await.ok()?;
        (ticket.status == TicketStatus::InReview).then_some(ticket)
    })
    .await;
    let run = eventually("the run to close", || async {
        let run = plane.runs(&key).await.ok()?.into_iter().next()?;
        run.status.is_final().then_some(run)
    })
    .await;
    let events: Vec<(EventKind, String)> = plane
        .run_events(&run.id, 0, 500)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.payload))
        .collect();
    assert_delivery(&scene, &ticket, &run, &events);
    handle.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_mode_every_tool_goes_over_http_to_the_orchestrator() {
    let scene = scene();
    let dir = tempfile::tempdir().unwrap();
    let memory_db = dir.path().join("memory.db");
    let server = build_orchestrator_server_for_agents(
        &dir.path().join("state.db"),
        AgentWiring {
            catalog: harness(),
            memory_db: Some(memory_db),
            reading_outside: Vec::new(),
        },
        fogon_app::ServerTuning::default(),
    )
    .await
    .unwrap();
    let admin = server.bootstrap_admin("test").await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(async move {
        server
            .serve(listener, async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let user = UserClient::new(&url, &admin).unwrap();
    user.apply_project(&Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    ))
    .await
    .unwrap();
    let registration = user.create_registration_token("boot", None).await.unwrap();
    let registered = register_runtime(
        &url,
        &registration.token,
        &RuntimeSpec {
            name: "local".to_owned(),
            labels: vec![],
            providers: vec!["claude-code".to_owned()],
            launchers: vec!["host".to_owned()],
            capacity: 1,
        },
    )
    .await
    .unwrap();
    let handle = build_remote_runtime(
        &url,
        registered.token.expose(),
        scene.parts.clone(),
        scene.settings.clone(),
    )
    .unwrap();
    assert!(handle.gateway_addr().is_some());
    user.post_message(&PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "fix the login".to_owned(),
        submission_id: None,
        origin: Origin::Api,
    })
    .await
    .unwrap();
    let key: TicketKey = "FOGO-1".parse().unwrap();
    let ticket = eventually("the delivery", || async {
        let ticket = user.ticket(&key).await.ok()?;
        (ticket.status == TicketStatus::InReview).then_some(ticket)
    })
    .await;
    let run = eventually("the run to close", || async {
        let run = user.runs(&key).await.ok()?.into_iter().next()?;
        run.status.is_final().then_some(run)
    })
    .await;
    let events: Vec<(EventKind, String)> = user
        .run_events(&run.id, 0, 500)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.payload))
        .collect();
    assert_delivery(&scene, &ticket, &run, &events);
    handle.stop().await;
    let _ = stop.send(());
    let _ = tokio::time::timeout(Duration::from_secs(5), serving).await;
}
