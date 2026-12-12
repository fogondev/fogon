//! The features of the daemon end to end over a local orchestrator: the chat, the board, the
//! pass, the activity, the stats and `fireTicket`, each reading what the orchestrator holds.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::sync::Arc;

use fogon_core::factory::application::{
    Environment, FactorySource, FactorySourceError, load_factory,
};
use fogon_core::factory::domain::{Factory, FactoryDraft, Timestamp};
use fogon_core::metrics::domain::CostRules;
use fogon_core::work::domain::EventKind;
use fogon_sqlite::SqliteStateStore;
use fogon_yaml::parse_factory;
use serde_json::{Value, json};

use crate::approvals::AgentsSetup;
use crate::chat::SendRequest;
use crate::engine::{
    DoctorSource, Engine, FactorySource as Source, FireFailure, LocalWorkspaces, Reach,
};
use crate::events::EventLog;
use crate::pass::{PassSetup, Tuning};
use crate::projects::{pass_setup, roster};
use crate::swap::Swap;
use crate::testing::Rig;

const FACTORY: &str = "orchestrator:
  mode: local
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
projects:
  - name: demo
    agent_profile: frontier
    repos:
      - url: https://github.com/example/demo
        home: true
";

struct Draft(FactoryDraft);

impl FactorySource for Draft {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

struct NoEnv;

impl Environment for NoEnv {
    fn var(&self, _: &str) -> Option<String> {
        None
    }
}

struct World {
    rig: Rig,
    engine: Arc<Engine>,
    events: Arc<EventLog>,
    _dir: tempfile::TempDir,
}

fn factory() -> Arc<Factory> {
    let draft = parse_factory("factory.yaml", FACTORY).unwrap();
    Arc::new(load_factory(&Draft(draft), &NoEnv).unwrap())
}

async fn world() -> World {
    let rig = Rig::new(&[("demo", "DEMO")]).await;
    let dir = tempfile::tempdir().unwrap();
    let state = SqliteStateStore::open(&dir.path().join("state.db"))
        .await
        .unwrap();
    let factory = factory();
    let events = Arc::new(EventLog::with_epoch("0000abcd".to_owned()));
    let setup: PassSetup = pass_setup(&factory);
    let source = Source {
        factory: Swap::new(factory.clone()),
        file: Some((dir.path().join("factory.yaml"), AgentsSetup::default())),
    };
    let engine = Arc::new(Engine::new(
        rig.control(),
        state,
        Reach {
            destination: "this machine".to_owned(),
            doctor: DoctorSource::Local,
            workspaces: Arc::new(LocalWorkspaces(rig.node.control_plane.clone(), None)),
        },
        (
            CostRules::from_factory(&factory),
            roster(&factory),
            setup,
            source,
        ),
        events.clone(),
    ));
    let _ = Tuning::from_env;
    World {
        rig,
        engine,
        events,
        _dir: dir,
    }
}

fn text(body: &str) -> SendRequest {
    SendRequest::parse(json!({"text": body}).to_string().as_bytes())
        .unwrap_or_else(|_| panic!("a valid body"))
}

#[tokio::test]
async fn a_chat_is_a_ticket_thread_the_agent_answers_in() {
    let w = world().await;
    let chat = w.engine.chat();
    let opened = chat.create_chat("demo").await.unwrap();
    let id = opened["id"].as_str().unwrap().to_owned();
    assert_eq!(id, "DEMO-1");
    assert_eq!(opened["agent_state"], "idle");

    let sent = chat
        .send("demo", &id, text("hello there"), Some("k1"))
        .await
        .unwrap();
    assert_eq!(sent["author"], "human");
    assert_eq!(sent["text"], "hello there");
    // The same key with the same message answers what the first send answered, and sends nothing.
    let again = chat
        .send("demo", &id, text("hello there"), Some("k1"))
        .await
        .unwrap();
    assert_eq!(again, sent);
    assert!(
        chat.send("demo", &id, text("other"), Some("k1"))
            .await
            .is_err(),
        "the key is for another message"
    );
    assert_eq!(
        chat.chat("demo", &id).await.unwrap()["agent_state"],
        "thinking"
    );

    let task = w.rig.claim().await;
    w.rig
        .report(
            &task.run.id,
            1,
            &[
                (EventKind::Text, "let me look"),
                (EventKind::Text, "hi, how can I help?"),
            ],
        )
        .await;
    w.rig.succeed(&task.run.id, (10, 5), &[]).await;
    let page = chat.messages("demo", &id, None, 50).await.unwrap();
    let messages = page["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "{page}");
    assert_eq!(messages[0]["text"], "hello there");
    assert_eq!(messages[1]["author"], "agent");
    assert_eq!(messages[1]["text"], "hi, how can I help?");
    assert_eq!(chat.chat("demo", &id).await.unwrap()["agent_state"], "idle");
    let listed = chat.get("demo").await.unwrap();
    assert_eq!(listed["chats"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn fire_ticket_creates_a_todo_ticket_and_repeats_by_key() {
    let w = world().await;
    let first = w
        .engine
        .fire("demo", "Fix the login", "details", Some("abc"))
        .await
        .map_err(|_| "fire failed")
        .unwrap();
    assert_eq!(first, json!({"issue": "DEMO-1", "status": "todo"}));
    let repeat = w
        .engine
        .fire("demo", "Fix the login", "details", Some("abc"))
        .await
        .map_err(|_| "fire failed")
        .unwrap();
    assert_eq!(repeat, first);
    assert!(matches!(
        w.engine.fire("demo", "Another", "", Some("abc")).await,
        Err(FireFailure::Conflict)
    ));
    assert!(matches!(
        w.engine.fire("nope", "x", "", None).await,
        Err(FireFailure::UnknownProject)
    ));
    let board = w.engine.service(None).await.ok().unwrap();
    assert_eq!(board["rail"][0]["key"], "DEMO-1", "{board}");
    assert_eq!(board["rail"][0]["status"], "todo");
}

#[tokio::test]
async fn a_finished_run_reaches_the_pass_and_the_activity_and_the_stats() {
    let w = world().await;
    w.engine
        .fire("demo", "Ship it", "", None)
        .await
        .map_err(|_| "fire")
        .unwrap();
    let task = w.rig.claim().await;
    w.rig
        .report(
            &task.run.id,
            1,
            &[(EventKind::ToolUse, r#"{"id":"t1","label":"Read"}"#)],
        )
        .await;
    w.rig
        .succeed(
            &task.run.id,
            (1_000, 500),
            &["https://github.com/example/demo/pull/7"],
        )
        .await;
    w.engine.refresh().await;

    let board = w.engine.service(Some("demo")).await.ok().unwrap();
    let pass = board["pass"].as_array().unwrap();
    assert_eq!(pass.len(), 1, "{board}");
    assert!(pass[0].to_string().contains("DEMO-1"), "{board}");

    let filter = crate::query::activity(&Vec::new()).unwrap();
    let activity = w.engine.activity(&filter).await.ok().unwrap();
    let runs = activity["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "{activity}");
    assert!(runs[0].to_string().contains("DEMO-1"), "{activity}");
    assert!(runs[0].to_string().contains("completed"), "{activity}");

    let stats = w
        .engine
        .stats(Timestamp(0), Timestamp(i64::MAX / 2), None)
        .await
        .ok()
        .unwrap();
    let doc: Value = serde_json::to_value(&stats).unwrap();
    assert!(
        doc.to_string().contains("1000"),
        "the tokens are counted: {doc}"
    );
    let _ = &w.events;
}

/// The sync plan names agent changes as such and carries the deprecation of `agent_profiles`
/// (D139), so the app shows what `fogon sync` shows.
#[tokio::test]
async fn the_sync_plan_lists_agent_changes_as_agents_and_carries_the_notes() {
    let world = world().await;
    let with_model = FACTORY.replace(
        "    provider: claude-code\nprojects:",
        "    provider: claude-code\n    model: opus\nprojects:",
    );
    let draft = parse_factory("factory.yaml", &with_model).unwrap();
    let factory = load_factory(&Draft(draft), &NoEnv).unwrap();
    let plan = world.engine.sync_plan(&factory).await.unwrap();
    let body = crate::sync::plan_json(&plan);
    let kinds: Vec<&str> = body["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"agent"), "{body}");
    let notes = body["notes"].as_array().expect("notes");
    assert!(
        notes
            .iter()
            .any(|note| note.as_str().unwrap().contains("deprecated")),
        "{body}"
    );
}

/// An apply that changes only an agent says so: the app reloads and shows it.
#[tokio::test]
async fn an_apply_that_changes_only_an_agent_reports_it() {
    let world = world().await;
    let with_model = FACTORY.replace(
        "    provider: claude-code\nprojects:",
        "    provider: claude-code\n    model: opus\nprojects:",
    );
    let draft = parse_factory("factory.yaml", &with_model).unwrap();
    let factory = load_factory(&Draft(draft), &NoEnv).unwrap();
    let plan = world.engine.sync_plan(&factory).await.unwrap();
    let report = world
        .engine
        .sync_apply(&factory, &plan.fingerprint)
        .await
        .unwrap();
    assert!(!report.is_empty(), "{report:?}");
    let body = crate::sync::report_json(&report);
    let kinds: Vec<&str> = body["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"agent"), "{body}");
}
