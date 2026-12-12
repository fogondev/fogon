//! `scope: agent` on the memory tools (S10, D146): the agent space is written only by proposals
//! a person approves, never by a tainted run, and the agent never names the space.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::sync::Arc;

use brasa_core::Brasa;
use brasa_core::application::InMemoryStore;
use brasa_core::application::ports::{MemoryStore as _, NoEvidence, Query, SystemClock};
use brasa_core::domain::{Policy, SpaceId};
use brasa_mcp::{AgentMemory, BrasaServer, Identity, Settings, StaticHost};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

type Memory = Brasa<InMemoryStore, NoEvidence, SystemClock>;

const AGENT_SPACE: &str = "acme/agents/reviewer";
const PROJECT_SPACE: &str = "acme/web";
const NOTE: &str = "The reviewer checks migrations before anything else.";

fn space(name: &str) -> SpaceId {
    SpaceId::new(name).unwrap()
}

fn server(tainted: bool, with_agent: bool) -> (BrasaServer, Arc<Memory>) {
    let memory = Arc::new(Brasa::new(
        InMemoryStore::new(),
        NoEvidence,
        SystemClock,
        Policy::default(),
    ));
    let identity = Identity::new(PROJECT_SPACE, "team", "web").unwrap();
    let mut host = StaticHost::new(identity, tainted);
    if with_agent {
        host = host.with_agent_space(space(AGENT_SPACE));
    }
    let dynamic: Arc<dyn AgentMemory> = memory.clone();
    (
        BrasaServer::new(dynamic, Arc::new(host), Settings::default()),
        memory,
    )
}

async fn call(server: &BrasaServer, tool: &str, arguments: Value) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("arguments are an object");
    };
    server.call_by_name(tool, arguments).await.unwrap()
}

fn text(result: &CallToolResult) -> String {
    serde_json::to_value(&result.content[0]).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn failed(result: &CallToolResult) -> bool {
    result.is_error == Some(true)
}

async fn entries_in(memory: &Memory, name: &str) -> usize {
    memory
        .store()
        .find(&Query::space(space(name), 100))
        .await
        .unwrap()
        .len()
}

#[test]
fn the_schemas_of_the_writing_tools_expose_scope_with_project_as_the_default() {
    for tool in BrasaServer::tool_definitions() {
        let schema = Value::Object((*tool.input_schema).clone());
        let scope = &schema["properties"]["scope"];
        match tool.name.as_ref() {
            "remember" | "reflect" => {
                assert_eq!(scope["default"], "project", "{}", tool.name);
                let text = scope.to_string() + &schema["$defs"].to_string();
                assert!(
                    text.contains("\"project\"") && text.contains("\"agent\""),
                    "{text}"
                );
                let required = schema["required"].to_string();
                assert!(!required.contains("scope"), "scope is optional: {required}");
            }
            other => assert!(scope.is_null(), "{other} takes no scope"),
        }
    }
}

#[tokio::test]
async fn a_remember_in_agent_scope_is_only_a_pending_proposal() {
    let (server, memory) = server(false, true);
    let reply = call(
        &server,
        "remember",
        json!({"task": "web/WEB-1", "text": NOTE, "scope": "agent"}),
    )
    .await;
    assert!(!failed(&reply), "{}", text(&reply));
    assert!(text(&reply).contains("person"), "{}", text(&reply));
    assert_eq!(entries_in(&memory, AGENT_SPACE).await, 0);
    assert_eq!(entries_in(&memory, PROJECT_SPACE).await, 0);
    let pending = memory.proposals(&space(AGENT_SPACE)).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].proposal.text, NOTE);
    assert_eq!(
        pending[0].proposal.task.as_ref().unwrap().as_str(),
        "web/WEB-1"
    );
    assert_eq!(
        memory.proposals(&space(PROJECT_SPACE)).await.unwrap().len(),
        0
    );
}

#[tokio::test]
async fn a_reflect_in_agent_scope_proposes_each_lesson_and_closes_nothing() {
    let (server, memory) = server(false, true);
    let reply = call(
        &server,
        "reflect",
        json!({"task": "web/WEB-1", "scope": "agent", "lessons": [
            {"text": NOTE, "outcomes": ["o1"]},
            {"text": "Ask for the rollback plan on every schema change.", "outcomes": ["o1"]},
        ]}),
    )
    .await;
    assert!(!failed(&reply), "{}", text(&reply));
    assert_eq!(
        memory.proposals(&space(AGENT_SPACE)).await.unwrap().len(),
        2
    );
    assert_eq!(entries_in(&memory, AGENT_SPACE).await, 0);
    // The project reflection of the task is still open: agent proposals did not close it.
    let project = call(
        &server,
        "reflect",
        json!({"task": "web/WEB-1", "lessons": []}),
    )
    .await;
    assert!(!failed(&project), "{}", text(&project));
}

#[tokio::test]
async fn approving_moves_the_proposal_into_the_agent_space_and_rejecting_discards_it() {
    let (server, memory) = server(false, true);
    for text in [NOTE, "Never merge a PR whose checks are still running."] {
        call(
            &server,
            "remember",
            json!({"task": "web/WEB-1", "text": text, "scope": "agent"}),
        )
        .await;
    }
    let agent = space(AGENT_SPACE);
    let pending = memory.proposals(&agent).await.unwrap();
    let entry = memory.approve(&agent, pending[0].id).await.unwrap();
    memory.reject(&agent, pending[1].id).await.unwrap();

    assert_eq!(memory.proposals(&agent).await.unwrap().len(), 0);
    let found = memory
        .store()
        .find(&Query::space(agent.clone(), 100))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, entry);
    assert_eq!(found[0].text, NOTE);
    assert!(found[0].pinned && !found[0].provenance.tainted);
    // A decided proposal cannot be decided again, nor in another space.
    assert!(memory.approve(&agent, pending[0].id).await.is_err());
    assert!(memory.reject(&agent, pending[1].id).await.is_err());
    assert_eq!(entries_in(&memory, PROJECT_SPACE).await, 0);
}

#[tokio::test]
async fn a_tainted_run_is_refused_in_agent_scope_and_nothing_is_stored() {
    let (server, memory) = server(true, true);
    for (tool, arguments) in [
        (
            "remember",
            json!({"task": "web/WEB-1", "text": NOTE, "scope": "agent"}),
        ),
        (
            "reflect",
            json!({"task": "web/WEB-1", "scope": "agent", "lessons": [{"text": NOTE, "outcomes": ["o1"]}]}),
        ),
    ] {
        let reply = call(&server, tool, arguments).await;
        assert!(failed(&reply), "{tool}: {}", text(&reply));
        assert!(text(&reply).contains("untrusted"), "{}", text(&reply));
    }
    assert_eq!(
        memory.proposals(&space(AGENT_SPACE)).await.unwrap().len(),
        0
    );
    assert_eq!(entries_in(&memory, AGENT_SPACE).await, 0);
}

#[tokio::test]
async fn a_run_without_an_agent_gets_a_clear_error_for_agent_scope() {
    let (server, memory) = server(false, false);
    let reply = call(
        &server,
        "remember",
        json!({"task": "web/WEB-1", "text": NOTE, "scope": "agent"}),
    )
    .await;
    assert!(failed(&reply));
    assert!(text(&reply).contains("no agent"), "{}", text(&reply));
    assert_eq!(
        memory.proposals(&space(AGENT_SPACE)).await.unwrap().len(),
        0
    );
}

#[tokio::test]
async fn the_project_scope_is_unchanged_and_the_agent_never_names_a_space() {
    let (server, memory) = server(false, true);
    for arguments in [
        json!({"task": "web/WEB-1", "text": NOTE}),
        json!({"task": "web/WEB-1", "text": NOTE, "scope": "project"}),
    ] {
        let reply = call(&server, "remember", arguments).await;
        assert!(!failed(&reply), "{}", text(&reply));
    }
    assert_eq!(entries_in(&memory, PROJECT_SPACE).await, 2);
    assert_eq!(
        memory.proposals(&space(AGENT_SPACE)).await.unwrap().len(),
        0
    );
    for scope in [json!("acme/agents/other"), json!("other")] {
        let reply = call(
            &server,
            "remember",
            json!({"task": "web/WEB-1", "text": NOTE, "scope": scope}),
        )
        .await;
        assert!(failed(&reply), "a scope is project or agent only");
    }
    let extra = call(
        &server,
        "remember",
        json!({"task": "web/WEB-1", "text": NOTE, "scope": "agent", "space": "acme/agents/other"}),
    )
    .await;
    assert!(failed(&extra) && text(&extra).contains("unknown field"));
    assert_eq!(entries_in(&memory, "acme/agents/other").await, 0);
}
