//! The agent's tools through their public interface: the work tools over the control plane and
//! Brasa's memory for the project of the run.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::ports::{MemoryStore as _, Query};
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::domain::Policy;
use brasa_core::domain::SpaceId;
use brasa_sqlite::SqliteStore;
use fogon_brasa::{
    BrasaTools, MemoryTools, ProjectWorkspaces, WorkTools, agent_space, project_identity,
    project_space,
};
use fogon_core::work::application::{MemoryPacks as _, PostMessage, ToolHost as _};
use fogon_core::work::domain::{ClaimRequest, Origin, Run, Ticket, TicketStatus};
use fogon_core::work::runtime::{ToolCall, ToolReply};
use fogon_core::work::testing::Harness;
use serde_json::{Value, json};

fn call(tool: &str, arguments: &Value) -> ToolCall {
    ToolCall {
        tool: tool.to_owned(),
        arguments: arguments.to_string(),
    }
}

/// A harness with one claimed run on FOGO-1.
async fn claimed() -> (Harness, Run, Ticket) {
    let harness = Harness::new();
    harness
        .plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "build the thing\nwith care".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let task = harness
        .plane
        .claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
        })
        .await
        .unwrap()
        .expect("a run");
    (harness, task.run, task.ticket)
}

fn json_of(reply: &ToolReply) -> Value {
    serde_json::from_str(&reply.content).expect("a JSON reply")
}

#[derive(Default)]
struct FakeMemory {
    calls: Mutex<Vec<String>>,
    proposals: Mutex<Vec<String>>,
}

#[async_trait]
impl MemoryTools for FakeMemory {
    async fn call(&self, ticket: &Ticket, call: &ToolCall) -> Option<ToolReply> {
        if call.tool != "recall" {
            return None;
        }
        self.calls
            .lock()
            .unwrap()
            .push(format!("{}:{}", ticket.project, call.tool));
        Some(ToolReply {
            content: "remembered".to_owned(),
            is_error: false,
        })
    }

    async fn propose(&self, _: &Ticket, reflection: &str) -> Result<(), String> {
        self.proposals.lock().unwrap().push(reflection.to_owned());
        Ok(())
    }
}

#[tokio::test]
async fn get_ticket_returns_the_ticket_and_its_thread() {
    let (harness, run, _) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    let reply = tools.call(&run, &call("get_ticket", &json!({}))).await;
    assert!(!reply.is_error, "{}", reply.content);
    let body = json_of(&reply);
    assert_eq!(body["key"], "FOGO-1");
    assert_eq!(body["project"], "fogon");
    assert_eq!(body["title"], "build the thing");
    assert_eq!(body["status"], "in_progress");
    assert_eq!(body["messages"][0]["author"], "human");
}

#[tokio::test]
async fn deliver_result_moves_the_ticket_and_keeps_the_result_after_the_run_closes() {
    for (outcome, status) in [
        ("done", TicketStatus::Done),
        ("review", TicketStatus::InReview),
        ("blocked", TicketStatus::Blocked),
    ] {
        let (harness, run, ticket) = claimed().await;
        harness.plane.start(&run.id, "local").await.unwrap();
        let tools = WorkTools::new(harness.plane.clone());
        let reply = tools
            .call(
                &run,
                &call(
                    "deliver_result",
                    &json!({"outcome": outcome, "summary": "all done", "pull_requests": ["https://github.com/acme/web/pull/7"]}),
                ),
            )
            .await;
        assert!(!reply.is_error, "{}", reply.content);
        assert_eq!(json_of(&reply)["status"], status.as_str());
        // The runtime closes the run with its last message: it must not undo the delivery.
        let mut completion = fogon_core::work::application::Completion::succeeded();
        completion.result = Some(fogon_core::work::domain::TicketResult {
            summary: "the last message".to_owned(),
            pull_requests: Vec::new(),
        });
        harness
            .plane
            .complete(&run.id, "local", completion)
            .await
            .unwrap();
        let after = harness.plane.ticket(&ticket.key).await.unwrap();
        assert_eq!(after.status, status, "{outcome}");
        let result = after.result.expect("a result");
        assert_eq!(result.summary, "all done");
        assert_eq!(result.pull_requests, ["https://github.com/acme/web/pull/7"]);
    }
}

#[tokio::test]
async fn deliver_result_refuses_what_is_not_an_outcome_or_not_a_pull_request() {
    let (harness, run, ticket) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    for arguments in [
        json!({"outcome": "great", "summary": "x"}),
        json!({"outcome": "done", "summary": "  "}),
        json!({"outcome": "done", "summary": "x", "pull_requests": ["javascript:alert(1)"]}),
        json!({"outcome": "done"}),
        json!({"outcome": "done", "summary": "x", "extra": 1}),
    ] {
        let reply = tools.call(&run, &call("deliver_result", &arguments)).await;
        assert!(reply.is_error, "{arguments}");
    }
    let still = harness.plane.ticket(&ticket.key).await.unwrap();
    assert_eq!(still.status, TicketStatus::InProgress, "nothing moved");
    assert!(still.result.is_none());
}

#[tokio::test]
async fn deliver_result_hands_the_reflection_to_memory_as_a_proposal() {
    let (harness, run, _) = claimed().await;
    let memory = Arc::new(FakeMemory::default());
    let tools = WorkTools::new(harness.plane.clone()).with_memory(memory.clone());
    let reply = tools
        .call(
            &run,
            &call(
                "deliver_result",
                &json!({"outcome": "done", "summary": "ok", "reflection": "run cargo fmt first"}),
            ),
        )
        .await;
    assert!(!reply.is_error);
    assert_eq!(json_of(&reply)["reflection_proposed"], true);
    assert_eq!(*memory.proposals.lock().unwrap(), ["run cargo fmt first"]);
}

#[tokio::test]
async fn link_pr_adds_a_pull_request_once() {
    let (harness, run, ticket) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    let url = "https://github.com/acme/web/pull/9";
    for _ in 0..2 {
        let reply = tools
            .call(&run, &call("link_pr", &json!({"url": url})))
            .await;
        assert!(!reply.is_error, "{}", reply.content);
    }
    let after = harness.plane.ticket(&ticket.key).await.unwrap();
    assert_eq!(after.result.unwrap().pull_requests, [url]);
    let bad = tools
        .call(
            &run,
            &call("link_pr", &json!({"url": "file:///etc/passwd"})),
        )
        .await;
    assert!(bad.is_error);
}

#[tokio::test]
async fn report_problem_is_acknowledged_and_a_bad_kind_is_not() {
    let (harness, run, _) = claimed().await;
    let tools = WorkTools::new(harness.plane.clone());
    let ok = tools
        .call(
            &run,
            &call(
                "report_problem",
                &json!({"kind": "credential", "summary": "gh token rejected"}),
            ),
        )
        .await;
    assert!(!ok.is_error);
    assert!(ok.content.contains("Report recorded"));
    let bad = tools
        .call(
            &run,
            &call(
                "report_problem",
                &json!({"kind": "gremlins", "summary": "boo"}),
            ),
        )
        .await;
    assert!(bad.is_error);
}

#[tokio::test]
async fn other_tools_go_to_memory_and_an_unknown_one_is_an_error() {
    let (harness, run, _) = claimed().await;
    let memory = Arc::new(FakeMemory::default());
    let tools = WorkTools::new(harness.plane.clone()).with_memory(memory.clone());
    let reply = tools.call(&run, &call("recall", &json!({}))).await;
    assert_eq!(reply.content, "remembered");
    assert_eq!(*memory.calls.lock().unwrap(), ["fogon:recall"]);
    let unknown = tools.call(&run, &call("rm_rf", &json!({}))).await;
    assert!(unknown.is_error);
    let bare = WorkTools::new(harness.plane.clone());
    assert!(bare.call(&run, &call("recall", &json!({}))).await.is_error);
}

async fn brasa() -> BrasaTools {
    let store = SqliteStore::open_in_memory().await.unwrap();
    BrasaTools::new(Arc::new(Brasa::new(
        store,
        NoEvidence,
        SystemClock,
        Policy::default(),
    )))
}

#[tokio::test]
async fn memory_tools_work_on_the_project_of_the_run_and_its_ticket() {
    let (_, _, ticket) = claimed().await;
    let memory = brasa().await;
    let remembered = memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "the build lives in make ci"}),
            ),
        )
        .await
        .expect("a memory tool");
    assert!(!remembered.is_error, "{}", remembered.content);
    let found = memory
        .call(
            &ticket,
            &call("recall", &json!({"task": "FOGO-1", "query": "make ci"})),
        )
        .await
        .unwrap();
    assert!(found.content.contains("make ci"), "{}", found.content);
    // Another ticket's key is not this run's task: Brasa's host refuses the claim.
    let other = memory
        .call(
            &ticket,
            &call("remember", &json!({"task": "FOGO-99", "text": "nope"})),
        )
        .await
        .unwrap();
    assert!(other.is_error);
    assert!(
        memory
            .call(&ticket, &call("get_ticket", &json!({})))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn the_pack_of_a_turn_holds_the_notes_of_the_ticket() {
    let (_, _, ticket) = claimed().await;
    let memory = brasa().await;
    memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "needle fact"}),
            ),
        )
        .await
        .unwrap();
    let pack = memory.pack(&ticket, &[]).await.unwrap().expect("a pack");
    assert!(pack.contains("needle fact"), "{pack}");
    assert!(pack.contains("FOGO-1"));
}

#[test]
fn spaces_are_named_by_workspace_and_never_collide() {
    let name = |space: Result<SpaceId, brasa_core::domain::IdError>| {
        space.map(|s| s.to_string()).map_err(|e| e.to_string())
    };
    let table = [
        ("default", "shop", "default/shop", "default/agents/shop"),
        ("acme", "fogon", "acme/fogon", "acme/agents/fogon"),
        // A project can be called `agents`: its space has two segments, an agent's has three.
        ("acme", "agents", "acme/agents", "acme/agents/agents"),
    ];
    for (workspace, name_in, project, agent) in table {
        assert_eq!(name(project_space(workspace, name_in)), Ok(project.into()));
        assert_eq!(name(agent_space(workspace, name_in)), Ok(agent.into()));
    }
    // No project space is ever an agent space, whatever the names.
    assert_ne!(
        project_space("acme", "agents").unwrap(),
        agent_space("acme", "agents").unwrap()
    );
    for bad in ["", "A", "a/b", "..", "a b"] {
        assert!(project_space("acme", bad).is_err(), "{bad:?}");
        assert!(agent_space("acme", bad).is_err(), "{bad:?}");
        assert!(project_space(bad, "shop").is_err(), "{bad:?}");
    }
    let identity = project_identity("acme", "fogon").unwrap();
    assert_eq!(identity.space.to_string(), "acme/fogon");
    assert_eq!(identity.agent.to_string(), "fogon");
}

struct InWorkspace(&'static str);

#[async_trait]
impl ProjectWorkspaces for InWorkspace {
    async fn workspace_of(&self, project: &str) -> Result<Option<String>, String> {
        Ok((project == "fogon").then(|| self.0.to_owned()))
    }
}

async fn written_in(workspaces: Option<&'static str>) -> Vec<String> {
    let (_, _, ticket) = claimed().await;
    let store = SqliteStore::open_in_memory().await.unwrap();
    let mut memory = BrasaTools::new(Arc::new(Brasa::new(
        store.clone(),
        NoEvidence,
        SystemClock,
        Policy::default(),
    )));
    if let Some(workspace) = workspaces {
        memory = memory.in_workspaces(Arc::new(InWorkspace(workspace)));
    }
    let reply = memory
        .call(
            &ticket,
            &call(
                "remember",
                &json!({"task": "FOGO-1", "text": "the build lives in make ci"}),
            ),
        )
        .await
        .expect("a memory tool");
    assert!(!reply.is_error, "{}", reply.content);
    let mut found = vec![];
    for space in ["fogon", "default/fogon", "acme/fogon", "acme/agents/fogon"] {
        let entries = store
            .find(&Query::space(SpaceId::new(space).unwrap(), 10))
            .await
            .unwrap();
        if !entries.is_empty() {
            found.push(space.to_owned());
        }
    }
    found
}

#[tokio::test]
async fn a_run_writes_to_the_space_of_its_workspace_and_project() {
    assert_eq!(written_in(Some("acme")).await, ["acme/fogon"]);
}

#[tokio::test]
async fn without_workspaces_a_run_writes_to_the_default_workspace() {
    assert_eq!(written_in(None).await, ["default/fogon"]);
}
