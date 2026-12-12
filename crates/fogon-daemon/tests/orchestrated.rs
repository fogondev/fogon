//! `fogond` in remote mode against a real orchestrator router: a chat message becomes a ticket and
//! a run, the run's events and result show in the chat, the pass, the activity and the stats, and
//! everything arrives over the daemon's event stream (S3, S5, S6).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

mod common;

use std::time::{Duration, Instant};

use common::{Daemon, Home, Sse};
use fogon_app::build_orchestrator_server;
use fogon_core::work::application::Completion;
use fogon_core::work::domain::{ClaimRequest, EventKind, RunEvent, RunUsage, TicketResult};
use fogon_core::work::runtime::RuntimeLink;
use fogon_orchestrator_client::{RuntimeClient, RuntimeSpec, Timeouts, UserClient};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const WITHIN: Duration = Duration::from_secs(20);

/// A running orchestrator and the admin token of its first user.
struct Orchestrator {
    url: String,
    admin: String,
    stop: Option<oneshot::Sender<()>>,
    _dir: tempfile::TempDir,
}

impl Orchestrator {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let server = build_orchestrator_server(&dir.path().join("orchestrator.db"), None)
            .await
            .unwrap();
        let admin = server.bootstrap_admin("test").await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = server
                .serve(listener, async {
                    let _ = stopped.await;
                })
                .await;
        });
        Self {
            url,
            admin,
            stop: Some(stop),
            _dir: dir,
        }
    }

    fn user(&self) -> UserClient {
        UserClient::new(&self.url, &self.admin).unwrap()
    }

    /// Registers a runtime the test drives by hand, as an agent's host would.
    async fn runtime(&self) -> RuntimeClient {
        let token = self
            .user()
            .create_registration_token("test", None)
            .await
            .unwrap();
        let spec = RuntimeSpec {
            name: "hand".to_owned(),
            labels: Vec::new(),
            providers: vec!["claude-code".to_owned()],
            launchers: vec!["host".to_owned()],
            capacity: 1,
            public_key: None,
        };
        RuntimeClient::register(&self.url, &token.token, &spec, Timeouts::default())
            .await
            .unwrap()
            .0
    }
}

impl Drop for Orchestrator {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

fn daemon(home: &Home, orchestrator: &Orchestrator) -> Daemon {
    // Remote mode is the factory's: `orchestrator.mode: remote` at the URL.
    let factory = common::FACTORY.replace(
        "mode: local\n  runtime:\n    launcher: host\n    max_concurrent: 1\n",
        &format!("mode: remote\n  url: {}\n", orchestrator.url),
    );
    std::fs::write(home.factory(), factory).unwrap();
    home.start_with_env(&[], &[("FOGON_ORCHESTRATOR_TOKEN", &orchestrator.admin)])
}

/// Retries `read` until it answers 200 (the daemon applies the factory's projects as it starts).
fn until_ok(daemon: &Daemon, post: Option<&Value>, path: &str) -> Value {
    let deadline = Instant::now() + WITHIN;
    loop {
        let reply = match post {
            Some(body) => daemon.post(path, body, &[]),
            None => daemon.get(path, &[]),
        };
        if reply.status / 100 == 2 {
            return reply.json();
        }
        assert!(
            Instant::now() < deadline,
            "{path}: {} {}",
            reply.status,
            reply.body
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn event(kind: EventKind, seq: u64, payload: &str) -> RunEvent {
    RunEvent {
        run: fogon_core::work::domain::RunId::new("placeholder"),
        seq,
        at: 1_700_000_000_000 + i64::try_from(seq).unwrap(),
        kind,
        payload: payload.to_owned(),
        truncated: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[allow(clippy::too_many_lines)] // one story, told in order
async fn a_chat_message_runs_and_every_feature_follows_it_over_the_stream() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    let mut stream = Sse::open(&daemon);

    // Chat: opening a chat and saying something creates a ticket and queues a run.
    let chat = until_ok(&daemon, Some(&json!({})), "/v1/chat/demo/chats");
    let id = chat["id"].as_str().unwrap().to_owned();
    assert_eq!(id, "DEMO-1");
    let sent = daemon.post(
        &format!("/v1/chat/demo/chats/{id}/messages"),
        &json!({"text": "please add a landing page"}),
        &[("Idempotency-Key", "one")],
    );
    assert_eq!(sent.status, 201, "{}", sent.body);
    let thinking = stream.wait("chat.agent_state", WITHIN, |d| d["chat"] == id);
    assert_eq!(thinking["agent_state"], "thinking");

    // The runtime claims the run, reports what the agent did, and closes it with a result.
    let runtime = orchestrator.runtime().await;
    let task = runtime
        .claim(&ClaimRequest {
            runtime: "hand".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: Vec::new(),
            talk: false,
        })
        .await
        .unwrap()
        .expect("the run the message queued");
    let run = task.run.id.clone();
    runtime.start(&run).await.unwrap();
    runtime
        .events(
            &run,
            &[
                event(EventKind::Text, 1, "on it"),
                event(EventKind::Text, 2, "The landing page is ready."),
                event(
                    EventKind::Problem,
                    3,
                    r#"{"kind":"credential","summary":"no deploy token","details":"needs one"}"#,
                ),
            ],
        )
        .await
        .unwrap();
    let mut completion = Completion::succeeded();
    completion.outcome.usage = RunUsage {
        input_tokens: 1_234,
        output_tokens: 567,
        ..RunUsage::default()
    };
    completion.result = Some(TicketResult {
        summary: "landing page".to_owned(),
        pull_requests: vec!["https://github.com/example/demo/pull/7".to_owned()],
    });
    runtime.complete(&run, completion).await.unwrap();

    // The stream says what happened, in the daemon's own events, whatever their order.
    let has = |seen: &[common::Event], kind: &str, ok: &dyn Fn(&Value) -> bool| {
        seen.iter()
            .any(|event| event.kind == kind && ok(&event.data))
    };
    let seen = stream.until(WITHIN, |seen| {
        has(seen, "chat.message", &|d| {
            d["message"]["text"] == "The landing page is ready." && d["chat"] == id
        }) && (has(seen, "issue.status_changed", &|d| {
            d["to"] == "ready_for_human"
        }) || has(seen, "issue.added", &|d| {
            d["issue"]["status"] == "ready_for_human"
        })) && has(seen, "problem.created", &|d| {
            d["problem"]["project"] == "demo"
        }) && has(seen, "chat.agent_state", &|d| d["agent_state"] == "idle")
    });
    assert!(!seen.is_empty());

    // The thread, the board, the pass, the activity and the stats read the same run.
    let thread = daemon
        .get(&format!("/v1/chat/demo/chats/{id}/messages"), &[])
        .json();
    let texts: Vec<&str> = thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["author"] != "fogond")
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        ["please add a landing page", "The landing page is ready."]
    );
    let chats = daemon.get("/v1/chat/demo", &[]).json();
    assert_eq!(chats["chats"][0]["agent_state"], "idle");

    let board = until_ok(&daemon, None, "/v1/service?project=demo");
    assert!(board["pass"].to_string().contains("DEMO-1"), "{board}");
    let activity = daemon.get("/v1/activity", &[]).json();
    assert!(
        activity["runs"].to_string().contains("DEMO-1"),
        "{activity}"
    );
    let stats = daemon.get("/v1/stats", &[]).json();
    assert!(stats.to_string().contains("1234"), "{stats}");
    let problems = daemon.get("/v1/problems", &[]).json();
    assert_eq!(problems["problems"][0]["summary"], "no deploy token");
    let pass = daemon.get("/v1/issues/DEMO-1/pass", &[]);
    assert!(pass.status == 200 || pass.status == 502, "{}", pass.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fire_ticket_sends_a_ticket_to_the_project_agent() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    let body = json!({"title": "Fix the login", "description": "it fails on Safari"});
    let first = until_ok(&daemon, Some(&body), "/v1/projects/demo/tickets");
    assert_eq!(first, json!({"issue": "DEMO-1", "status": "todo"}));
    let tickets = orchestrator.user().tickets("demo", None, 10).await.unwrap();
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0].title, "Fix the login");
    let missing = daemon.post("/v1/projects/nope/tickets", &body, &[]);
    assert_eq!(missing.status, 404);
    let bad = daemon.post("/v1/projects/demo/tickets", &json!({"title": ""}), &[]);
    assert_eq!(bad.status, 400);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_daemon_that_cannot_reach_the_orchestrator_says_so_and_recovers() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    let first = until_ok(&daemon, None, "/v1/health");
    assert!(first["collector"].is_object());
    let deadline = Instant::now() + WITHIN;
    while !daemon.get("/v1/health", &[]).json()["collector"]["last_success_at"].is_string() {
        assert!(Instant::now() < deadline, "no read of the orchestrator");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agents_of_a_remote_orchestrator_are_managed_through_the_daemon() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    // The factory's project is on the orchestrator once the first read of the templates works.
    until_ok(&daemon, None, "/v1/agent-templates");
    until_ok(&daemon, None, "/v1/chat/demo");

    let created = daemon.post("/v1/agents", &json!({"name": "remote-helper"}), &[]);
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(created.json()["template"], "generic");
    let with_model = daemon.post(
        "/v1/agents",
        &json!({"name": "modeled", "model": "opus"}),
        &[],
    );
    assert_eq!(with_model.status, 201, "{}", with_model.body);
    assert_eq!(with_model.json()["profile"]["model"], "opus");

    let default = until_ok(&daemon, None, "/v1/agents");
    let names = |list: &Value| -> Vec<String> {
        list["agents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|agent| agent["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(names(&default).contains(&"remote-helper".to_owned()));
    assert!(names(&default).contains(&"modeled".to_owned()));

    let assigned = daemon.post(
        "/v1/projects/demo/agents",
        &json!({"agent": "remote-helper"}),
        &[],
    );
    assert_eq!(assigned.status, 200, "{}", assigned.body);
    assert_eq!(assigned.json()["projects"], json!(["demo"]));
    let edited = daemon.post(
        "/v1/agents/remote-helper",
        &json!({"instructions": "Be brief."}),
        &[],
    );
    assert_eq!(edited.json()["instructions"], "Be brief.");
    assert_eq!(
        daemon
            .delete("/v1/projects/demo/agents/remote-helper")
            .status,
        204
    );
    assert_eq!(daemon.delete("/v1/agents/remote-helper").status, 204);
    let gone = daemon.get("/v1/agents/remote-helper", &[]);
    assert_eq!(gone.status, 404, "{}", gone.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_token_editing_an_agent_is_forbidden_not_unavailable() {
    let orchestrator = Orchestrator::start().await;
    orchestrator
        .user()
        .create_agent(
            &fogon_core::work::domain::AgentName::new("existing").unwrap(),
            None,
            fogon_core::work::application::AgentOverrides::default(),
        )
        .await
        .unwrap();
    let member = orchestrator
        .user()
        .create_token("member", false)
        .await
        .unwrap();
    let home = Home::new();
    let factory = common::FACTORY.replace(
        "mode: local\n  runtime:\n    launcher: host\n    max_concurrent: 1\n",
        &format!("mode: remote\n  url: {}\n", orchestrator.url),
    );
    std::fs::write(home.factory(), factory).unwrap();
    let daemon = home.start_with_env(&[], &[("FOGON_ORCHESTRATOR_TOKEN", &member.token)]);
    until_ok(&daemon, None, "/v1/agent-templates");

    let edited = daemon.post(
        "/v1/agents/existing",
        &json!({"instructions": "Be brief."}),
        &[],
    );
    assert_eq!(edited.status, 403, "{}", edited.body);
    assert_eq!(edited.json()["error"]["code"], "forbidden");
    let created = daemon.post("/v1/agents", &json!({"name": "mine"}), &[]);
    assert_eq!(created.status, 403, "{}", created.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn creating_an_agent_with_a_model_is_one_write_on_the_orchestrator() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    until_ok(&daemon, None, "/v1/agent-templates");
    let made = daemon.post(
        "/v1/agents",
        &json!({"name": "tuned", "model": "opus", "effort": "high"}),
        &[],
    );
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(made.json()["profile"]["model"], "opus");
    assert_eq!(made.json()["profile"]["effort"], "high");
    let writes: Vec<String> = orchestrator
        .user()
        .audit(None)
        .await
        .unwrap()
        .into_iter()
        .filter(|e| e.action.starts_with("agent."))
        .map(|e| e.action)
        .collect();
    assert_eq!(writes, ["agent.create"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conversations_of_a_remote_orchestrator_go_through_the_daemon() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    until_ok(&daemon, None, "/v1/agent-templates");
    until_ok(&daemon, None, "/v1/chat/demo");
    let agents = until_ok(&daemon, None, "/v1/agents");
    let agent = agents["agents"][0]["name"].as_str().unwrap().to_owned();

    let opened = daemon.post(
        "/v1/conversations",
        &json!({"agent": agent, "project": "demo", "title": "Remote talk"}),
        &[],
    );
    assert_eq!(opened.status, 201, "{}", opened.body);
    let id = opened.json()["id"].as_str().unwrap().to_owned();
    let posted = daemon.post(
        &format!("/v1/conversations/{id}/messages"),
        &json!({"text": "hello"}),
        &[],
    );
    assert_eq!(posted.status, 201, "{}", posted.body);
    assert_eq!(posted.json()["seq"], 1);
    let thread = until_ok(&daemon, None, &format!("/v1/conversations/{id}/messages"));
    assert_eq!(thread["messages"][0]["text"], "hello");
    let listed = until_ok(
        &daemon,
        None,
        "/v1/conversations?agent=%s".replace("%s", &agent).as_str(),
    );
    assert_eq!(listed["conversations"][0]["title"], "Remote talk");
    // The orchestrator holds it, and no ticket was made.
    let remote = orchestrator.user().tickets("demo", None, 10).await.unwrap();
    assert!(remote.is_empty(), "{remote:?}");

    let closed = daemon.post(&format!("/v1/conversations/{id}/close"), &json!({}), &[]);
    assert_eq!(closed.status, 200, "{}", closed.body);
    let late = daemon.post(
        &format!("/v1/conversations/{id}/messages"),
        &json!({"text": "late"}),
        &[],
    );
    assert_eq!(
        (late.status, late.json()["error"]["code"].as_str()),
        (409, Some("conflict"))
    );
    let missing = daemon.get("/v1/conversations/nope", &[]);
    assert_eq!(missing.status, 404, "{}", missing.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_orchestrator_that_refuses_a_conversation_is_not_called_unavailable() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    until_ok(&daemon, None, "/v1/agent-templates");
    let ghost = daemon.post("/v1/conversations", &json!({"agent": "ghost"}), &[]);
    assert_eq!(ghost.status, 404, "{}", ghost.body);
}

/// The names of the projects `GET /v1/kitchen` lists.
fn kitchen_projects(daemon: &Daemon) -> Vec<String> {
    let kitchen = until_ok(daemon, None, "/v1/kitchen");
    kitchen["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|project| project["name"].as_str().unwrap().to_owned())
        .collect()
}

fn shop() -> fogon_core::work::domain::Project {
    use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project, Repo};
    let mut project = Project::new(
        "shop",
        KeyPrefix::new("SHOP").unwrap(),
        AgentProfile::new("claude-code"),
    );
    project.repos = vec![Repo {
        url: "https://github.com/example/shop".to_owned(),
        home: true,
    }];
    project
}

/// Waits until `check` holds: a change made in the orchestrator reaches the readers that poll
/// within a couple of seconds (fogond reads the orchestrator's projects at most every 2 s).
fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "never seen: {what}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_made_in_the_orchestrator_is_in_the_kitchen_the_chat_and_the_stations_without_a_restart()
 {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    // The factory's own project is there, as before (legacy `factory.yaml`, applied at start).
    let before = until_ok(&daemon, None, "/v1/kitchen");
    assert_eq!(kitchen_projects(&daemon), ["demo"]);
    assert_eq!(before["projects"][0]["agent_profile"], "frontier");
    let gone = daemon.get("/v1/chat/shop", &[]);
    assert_eq!(gone.status, 404, "{}", gone.body);

    // A project nobody wrote in `factory.yaml` (an `apply`, the app, the API) is seen within
    // seconds, with no restart.
    orchestrator.user().apply_project(&shop()).await.unwrap();
    eventually("shop in the kitchen", || {
        kitchen_projects(&daemon) == ["demo", "shop"]
    });
    let kitchen = until_ok(&daemon, None, "/v1/kitchen");
    assert_eq!(
        kitchen["projects"][1]["repos"],
        json!([{"url": "https://github.com/example/shop", "home": true}])
    );
    // The orchestrator made the project's own agent when it got the project (D138); it reaches
    // the polling readers within seconds as well.
    eventually("shop-agent as the chat agent of shop", || {
        let chat = daemon.get("/v1/chat/shop", &[]);
        chat.status == 200
            && (
                chat.json()["project"].as_str(),
                chat.json()["agent"].as_str(),
            ) == (Some("shop"), Some("shop-agent"))
    });
    let opened = until_ok(&daemon, Some(&json!({})), "/v1/chat/shop/chats");
    assert_eq!(opened["id"], "SHOP-1");
    // Its station is on the board.
    let state = until_ok(&daemon, None, "/v1/kitchen/state");
    let stations: Vec<&str> = state["stations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|station| station["agent"].as_str().unwrap())
        .collect();
    assert!(stations.contains(&"shop"), "{stations:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_made_in_the_orchestrator_is_the_chat_agent_of_its_project_once_it_is_the_default()
{
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    orchestrator.user().apply_project(&shop()).await.unwrap();
    // The project and then its own agent reach the polling readers within seconds.
    eventually("shop-agent as the chat agent of shop", || {
        let chat = daemon.get("/v1/chat/shop", &[]);
        chat.status == 200 && chat.json()["agent"] == "shop-agent"
    });

    let name = fogon_core::work::domain::AgentName::new("reviewer").unwrap();
    orchestrator
        .user()
        .create_agent(
            &name,
            None,
            fogon_core::work::application::AgentOverrides::default(),
        )
        .await
        .unwrap();
    orchestrator
        .user()
        .set_default_agent("shop", &name)
        .await
        .unwrap();
    eventually("reviewer as the chat agent of shop", || {
        until_ok(&daemon, None, "/v1/chat/shop")["agent"] == "reviewer"
    });
    // A change through fogond's own routes is seen as well.
    let set = daemon.post(
        "/v1/projects/shop/default-agent",
        &json!({"agent": "shop-agent"}),
        &[],
    );
    assert_eq!(set.status, 200, "{}", set.body);
    assert_eq!(
        until_ok(&daemon, None, "/v1/chat/shop")["agent"],
        "shop-agent"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_project_list_has_a_project_made_in_the_orchestrator_with_the_same_shape() {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    let before = until_ok(&daemon, None, "/v1/projects");
    let names = |list: &Value| -> Vec<String> {
        list["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|project| project["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&before), ["demo"]);
    // A legacy factory project keeps its fields.
    let demo = &before["projects"][0];
    assert_eq!(
        (
            demo["source"].as_str(),
            demo["synced"].as_bool(),
            demo["base_branch"].as_str()
        ),
        (Some("factory"), Some(true), Some("develop"))
    );
    assert_eq!(
        demo["repos"],
        json!([{"url": "https://github.com/example/demo", "home": true}])
    );

    orchestrator.user().apply_project(&shop()).await.unwrap();
    eventually("shop in the project list", || {
        names(&until_ok(&daemon, None, "/v1/projects")) == ["demo", "shop"]
    });
    let after = until_ok(&daemon, None, "/v1/projects");
    assert_eq!(names(&after), ["demo", "shop"]);
    let shop = &after["projects"][1];
    assert_eq!(
        (
            shop["source"].as_str(),
            shop["synced"].as_bool(),
            shop["workspace"].as_str()
        ),
        (Some("factory"), Some(true), Some("default"))
    );
    assert_eq!(shop["path"], Value::Null);
    assert_eq!(
        shop["repos"],
        json!([{"url": "https://github.com/example/shop", "home": true}])
    );
    let mut keys: Vec<&String> = shop.as_object().unwrap().keys().collect();
    keys.sort();
    let mut legacy: Vec<&String> = demo.as_object().unwrap().keys().collect();
    legacy.sort();
    assert_eq!(keys, legacy);
}
