//! The sandbox image of an agent (S4, T3.7, D153): optional, validated where it is written, kept
//! by create, put and the wire, and carried by the claim so the runtime's pool can make the pair's
//! sandbox from it. An agent with none keeps the machine's image.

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

#[test]
fn an_agent_with_no_image_runs_with_the_machines_and_its_claim_carries_none() {
    let harness = Harness::new();
    assert_eq!(agent_of(&harness).sandbox_image, None);
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("a task");
    assert_eq!(task.sandbox_image, None);
    assert!(
        !serde_json::to_string(&TaskDto::from(&task))
            .expect("json")
            .contains("sandbox"),
        "an unset image is not on the wire: an older runtime reads the same task"
    );
}

#[test]
fn the_claim_of_a_run_carries_the_image_of_its_agent_as_it_is_when_claimed() {
    let harness = Harness::new();
    let mut agent = agent_of(&harness);
    agent.sandbox_image = Some("fogon-sandbox:gpu".to_owned());
    block_on(harness.plane.put_agent(agent)).expect("put");
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("a task");
    assert_eq!(task.sandbox_image.as_deref(), Some("fogon-sandbox:gpu"));
    let back = RunTask::try_from(TaskDto::from(&task)).expect("task");
    assert_eq!(back.sandbox_image, task.sandbox_image, "through the wire");
}

#[test]
fn an_image_that_is_not_valid_is_refused_and_nothing_is_written() {
    let harness = Harness::new();
    let mut agent = agent_of(&harness);
    agent.sandbox_image = Some("two words".to_owned());
    let error = block_on(harness.plane.put_agent(agent)).expect_err("refused");
    assert!(error.to_string().contains("sandbox.image"), "{error}");
    assert_eq!(agent_of(&harness).sandbox_image, None);
}

#[test]
fn a_new_agent_takes_the_image_it_is_created_with_and_none_otherwise() {
    let harness = Harness::new();
    let made = block_on(harness.plane.create_agent(
        &WorkspaceName::default(),
        AgentName::new("gpu").expect("name"),
        None,
        AgentOverrides {
            sandbox_image: Some("fogon-sandbox:gpu".to_owned()),
            ..AgentOverrides::default()
        },
    ))
    .expect("create");
    assert_eq!(made.sandbox_image.as_deref(), Some("fogon-sandbox:gpu"));
    let plain = block_on(harness.plane.create_agent(
        &WorkspaceName::default(),
        AgentName::new("plain").expect("name"),
        None,
        AgentOverrides::default(),
    ))
    .expect("create");
    assert_eq!(plain.sandbox_image, None);
}

#[test]
fn the_image_crosses_the_wire_in_the_agent_the_create_body_and_the_put_body() {
    let mut agent = agent_of(&Harness::new());
    agent.sandbox_image = Some("img:1".to_owned());
    let dto = AgentDto::from(&agent);
    assert_eq!(dto.sandbox.image.as_deref(), Some("img:1"));
    assert_eq!(
        Agent::try_from(dto)
            .expect("agent")
            .sandbox_image
            .as_deref(),
        Some("img:1")
    );
    let json = serde_json::to_value(AgentDto::from(&agent)).expect("json");
    assert_eq!(json["sandbox"]["image"], "img:1");
    agent.sandbox_image = None;
    let json = serde_json::to_value(AgentDto::from(&agent)).expect("json");
    assert!(json.get("sandbox").is_none(), "{json}");

    let body: CreateAgentBody =
        serde_json::from_value(serde_json::json!({"name": "a", "sandbox": {"image": "x:1"}}))
            .expect("body");
    assert_eq!(
        body.overrides()
            .expect("overrides")
            .sandbox_image
            .as_deref(),
        Some("x:1")
    );
    let put: PutAgentBody = serde_json::from_value(serde_json::json!({
        "name": "a", "profile": {"provider": "claude-code"}, "sandbox": {"image": "y:2"}
    }))
    .expect("body");
    let workspace = WorkspaceName::default();
    assert_eq!(
        put.into_agent(workspace)
            .expect("agent")
            .sandbox_image
            .as_deref(),
        Some("y:2")
    );
}
