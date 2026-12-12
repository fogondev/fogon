//! The MCP servers of an agent (S7, T3.5, D144): validated where they are written, kept by create,
//! put and the wire, and carried by the claim so the runtime renders them and the guard enforces
//! their tools. `fogon` is never part of the declaration. A conversation turn carries none.

use super::wire::*;
use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn claim_request() -> ClaimRequest {
    ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }
}

fn post(harness: &Harness) {
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Do it".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
}

fn agent_of(harness: &Harness) -> Agent {
    let project = block_on(harness.plane.projects())
        .expect("projects")
        .into_iter()
        .next()
        .expect("the project");
    block_on(harness.plane.agent(
        &project.workspace,
        &project.default_agent.expect("a default agent"),
    ))
    .expect("agent")
    .expect("exists")
}

fn acme() -> McpServer {
    McpServer {
        name: "acme".to_owned(),
        transport: McpTransport::Stdio {
            command: "npx".to_owned(),
            args: vec!["-y".to_owned(), "@acme/mcp".to_owned()],
            install: Some("npm i -g @acme/mcp".to_owned()),
        },
        secrets: vec![SecretName::new("ACME_TOKEN").expect("name")],
        tools: vec!["search".to_owned()],
    }
}

#[test]
fn an_agent_without_servers_claims_a_task_with_none_and_nothing_on_the_wire() {
    let harness = Harness::new();
    assert_eq!(agent_of(&harness).mcp_servers.len(), 0);
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("a task");
    assert_eq!(task.mcp_servers.len(), 0);
    assert!(
        !serde_json::to_string(&TaskDto::from(&task))
            .expect("json")
            .contains("mcp"),
        "an older runtime reads the same task"
    );
}

#[test]
fn the_claim_carries_the_servers_of_the_agent_and_they_cross_the_wire() {
    let harness = Harness::new();
    let mut agent = agent_of(&harness);
    agent.mcp_servers = vec![acme()];
    block_on(harness.plane.put_agent(agent)).expect("put");
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("a task");
    assert_eq!(task.mcp_servers, vec![acme()]);
    let back = RunTask::try_from(TaskDto::from(&task)).expect("task");
    assert_eq!(back.mcp_servers, vec![acme()]);
}

#[test]
fn fogon_cannot_be_declared_and_a_bad_declaration_writes_nothing() {
    let harness = Harness::new();
    let mut agent = agent_of(&harness);
    let mut server = acme();
    server.name = "fogon".to_owned();
    agent.mcp_servers = vec![server];
    let error = block_on(harness.plane.put_agent(agent.clone())).expect_err("refused");
    assert!(
        error.to_string().contains("`fogon` is always present"),
        "{error}"
    );
    agent.mcp_servers = vec![acme(), acme()];
    assert!(block_on(harness.plane.put_agent(agent)).is_err());
    assert_eq!(agent_of(&harness).mcp_servers.len(), 0);
}

#[test]
fn a_new_agent_takes_the_servers_it_is_created_with_and_none_otherwise() {
    let harness = Harness::new();
    let made = block_on(harness.plane.create_agent(
        &WorkspaceName::default(),
        AgentName::new("withmcp").expect("name"),
        None,
        AgentOverrides {
            mcp_servers: Some(vec![acme()]),
            ..AgentOverrides::default()
        },
    ))
    .expect("create");
    assert_eq!(made.mcp_servers, vec![acme()]);
    let plain = block_on(harness.plane.create_agent(
        &WorkspaceName::default(),
        AgentName::new("plain").expect("name"),
        None,
        AgentOverrides::default(),
    ))
    .expect("create");
    assert_eq!(plain.mcp_servers.len(), 0);
}

#[test]
fn the_servers_cross_the_wire_in_the_agent_the_create_body_and_the_put_body() {
    let mut agent = agent_of(&Harness::new());
    agent.mcp_servers = vec![acme()];
    let json = serde_json::to_value(AgentDto::from(&agent)).expect("json");
    assert_eq!(json["mcp_servers"][0]["transport"], "stdio");
    assert_eq!(json["mcp_servers"][0]["command"], "npx");
    assert_eq!(json["mcp_servers"][0]["secrets"][0], "ACME_TOKEN");
    assert_eq!(
        Agent::try_from(AgentDto::from(&agent))
            .expect("agent")
            .mcp_servers,
        vec![acme()]
    );
    agent.mcp_servers.clear();
    let json = serde_json::to_value(AgentDto::from(&agent)).expect("json");
    assert!(json.get("mcp_servers").is_none(), "{json}");

    let body: CreateAgentBody = serde_json::from_value(serde_json::json!({
        "name": "a",
        "mcp_servers": [{"name": "docs", "transport": "http", "url": "https://d.example/mcp", "tools": ["read"]}]
    }))
    .expect("body");
    let servers = body
        .overrides()
        .expect("overrides")
        .mcp_servers
        .expect("some");
    assert_eq!(servers[0].name, "docs");
    let put: PutAgentBody = serde_json::from_value(serde_json::json!({
        "name": "a", "profile": {"provider": "claude-code"},
        "mcp_servers": [{"name": "fogon", "transport": "http", "url": "https://d.example/mcp"}]
    }))
    .expect("body");
    let error = put
        .into_agent(WorkspaceName::default())
        .expect_err("fogon refused");
    assert!(error.to_string().contains("`fogon`"), "{error}");
}
