//! `create_ticket` (S13, T7.2, D160): an agent hands work to another through the run's tool. These
//! tests go through the public tool host, the way `fogon-mcp` reaches it with a run's token.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)] // test code

use fogon_brasa::WorkTools;
use fogon_core::work::application::{PostMessage, TicketFilter, ToolHost as _};
use fogon_core::work::domain::{
    AgentName, CanCreate, ClaimRequest, KeyPrefix, Origin, Project, Run, RunStatus, Ticket,
    TicketStatus, WorkspaceName,
};
use fogon_core::work::runtime::{ToolCall, ToolReply};
use fogon_core::work::testing::Harness;
use serde_json::{Value, json};

fn call(arguments: &Value) -> ToolCall {
    ToolCall {
        tool: "create_ticket".to_owned(),
        arguments: arguments.to_string(),
    }
}

fn body(title: &str, project: Option<&str>) -> Value {
    let mut body = json!({
        "title": title,
        "description": "The sync gives up on the first error.",
        "acceptance_criteria": ["the sync retries three times"]
    });
    if let Some(project) = project {
        body["project"] = json!(project);
    }
    body
}

fn json_of(reply: &ToolReply) -> Value {
    serde_json::from_str(&reply.content).expect("a JSON reply")
}

fn named(text: &str) -> AgentName {
    AgentName::new(text).expect("name")
}

/// Projects `fogon` and `site` in the default workspace, each with room for many runs; the agent
/// of `fogon` is `fogon-agent`, the one of `site` is `site-agent`.
async fn rig() -> Harness {
    let harness = Harness::new();
    let site = Project::new(
        "site",
        KeyPrefix::new("SITE").expect("prefix"),
        fogon_core::work::domain::AgentProfile::new("claude-code"),
    );
    harness.plane.apply_project(site).await.unwrap();
    for mut project in harness.plane.projects().await.unwrap() {
        project.max_concurrent_runs = 50;
        harness.plane.apply_project(project).await.unwrap();
    }
    harness
}

async fn set_can_create(harness: &Harness, agent: &str, can_create: Option<CanCreate>) {
    let mut found = harness
        .plane
        .agent(&WorkspaceName::default(), &named(agent))
        .await
        .unwrap()
        .expect("the agent");
    found.can_create = can_create;
    harness.plane.put_agent(found).await.unwrap();
}

async fn human_run(harness: &Harness, project: &str) -> Run {
    harness
        .plane
        .post_message(PostMessage {
            project: project.to_owned(),
            ticket: None,
            text: "the human work".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    claim(harness).await
}

async fn claim(harness: &Harness) -> Run {
    harness
        .plane
        .claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: false,
        })
        .await
        .unwrap()
        .expect("a queued run")
        .run
}

async fn tickets(harness: &Harness) -> Vec<Ticket> {
    harness
        .plane
        .tickets(&TicketFilter::default(), 100)
        .await
        .unwrap()
}

fn refused(reply: &ToolReply, needle: &str) {
    assert!(reply.is_error, "{}", reply.content);
    assert!(reply.content.contains(needle), "{}", reply.content);
}

#[tokio::test]
async fn an_agent_of_projects_creates_nothing_until_its_can_create_says_so() {
    let harness = rig().await;
    let tools = WorkTools::new(harness.plane.clone());
    let run = human_run(&harness, "fogon").await;
    let before = tickets(&harness).await.len();

    let reply = tools.call(&run, &call(&body("Retry", Some("fogon")))).await;
    refused(&reply, "can_create");
    let reply = tools.call(&run, &call(&body("Retry", None))).await;
    refused(&reply, "can_create");

    set_can_create(&harness, "fogon-agent", Some(CanCreate::None)).await;
    let reply = tools.call(&run, &call(&body("Retry", Some("fogon")))).await;
    refused(&reply, "can_create");
    assert_eq!(tickets(&harness).await.len(), before, "nothing was made");
}

#[tokio::test]
async fn a_ticket_made_by_an_agent_goes_straight_to_the_queue_with_its_origin_and_creator() {
    let harness = rig().await;
    set_can_create(&harness, "fogon-agent", Some(CanCreate::Projects)).await;
    let tools = WorkTools::new(harness.plane.clone());
    let run = human_run(&harness, "fogon").await;

    let reply = tools
        .call(&run, &call(&body("Add a retry", Some("fogon"))))
        .await;
    assert!(!reply.is_error, "{}", reply.content);
    let made = json_of(&reply);
    assert_eq!(made["key"], "FOGO-2");
    assert_eq!(made["status"], "todo");
    assert_eq!(made["origin"], "agent");

    let ticket = harness
        .plane
        .ticket(&"FOGO-2".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(ticket.origin, Origin::Agent);
    assert_eq!(ticket.status, TicketStatus::Todo);
    assert_eq!(ticket.title, "Add a retry");
    assert!(
        ticket.description.contains("the sync retries three times"),
        "{}",
        ticket.description
    );
    let creation = ticket.creation.clone().expect("who made it");
    assert_eq!(creation.agent, named("fogon-agent"));
    assert_eq!(creation.run, run.id);
    assert_eq!(creation.depth, 1);
    assert_eq!(ticket.agent, Some(named("fogon-agent")));
    let runs = harness.plane.runs(&ticket.key).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Queued);
    assert_eq!(runs[0].agent, Some(named("fogon-agent")));
    // The listing and the first ticket still say what they were.
    let first = harness
        .plane
        .ticket(&"FOGO-1".parse().unwrap())
        .await
        .unwrap();
    assert_eq!((first.origin, first.creation), (Origin::Chat, None));
}

#[tokio::test]
async fn can_create_projects_stays_in_the_agents_projects_and_workspace_reaches_every_project_and_the_workspace()
 {
    let harness = rig().await;
    let tools = WorkTools::new(harness.plane.clone());
    let run = human_run(&harness, "fogon").await;

    set_can_create(&harness, "fogon-agent", Some(CanCreate::Projects)).await;
    refused(
        &tools
            .call(&run, &call(&body("Elsewhere", Some("site"))))
            .await,
        "can_create",
    );
    refused(
        &tools.call(&run, &call(&body("Planning", None))).await,
        "can_create",
    );

    set_can_create(&harness, "fogon-agent", Some(CanCreate::Workspace)).await;
    let reply = tools
        .call(&run, &call(&body("For the site", Some("site"))))
        .await;
    assert!(!reply.is_error, "{}", reply.content);
    let site = harness
        .plane
        .ticket(&"SITE-1".parse().unwrap())
        .await
        .unwrap();
    // It is queued for the default agent of the project it lands in.
    assert_eq!(site.agent, Some(named("site-agent")));
    let runs = harness.plane.runs(&site.key).await.unwrap();
    assert_eq!(runs[0].agent, Some(named("site-agent")));
    assert_eq!(site.creation.unwrap().agent, named("fogon-agent"));

    // A workspace ticket needs the workspace's prefix, waits in the backlog and has no run.
    refused(
        &tools.call(&run, &call(&body("Planning", None))).await,
        "prefix",
    );
    harness
        .plane
        .set_workspace_key_prefix(
            &WorkspaceName::default(),
            Some(KeyPrefix::new("ACME").expect("prefix")),
        )
        .await
        .unwrap();
    let reply = tools.call(&run, &call(&body("Planning", None))).await;
    assert!(!reply.is_error, "{}", reply.content);
    let made = json_of(&reply);
    assert_eq!(made["key"], "ACME-1");
    assert_eq!(made["status"], "backlog");
    let workspace_ticket = harness
        .plane
        .workspace_ticket_in(&WorkspaceName::default(), &"ACME-1".parse().unwrap())
        .await
        .unwrap()
        .ticket;
    assert_eq!(workspace_ticket.origin, Origin::Agent);
    assert_eq!(
        workspace_ticket.creation.unwrap().agent,
        named("fogon-agent")
    );
}

#[tokio::test]
async fn the_target_never_leaves_the_workspace_and_no_argument_widens_what_the_agent_may_do() {
    let harness = rig().await;
    set_can_create(&harness, "fogon-agent", Some(CanCreate::Workspace)).await;
    let other = WorkspaceName::new("other").unwrap();
    harness.plane.create_workspace(other.clone()).await.unwrap();
    let mut elsewhere = Project::new(
        "elsewhere",
        KeyPrefix::new("ELSE").expect("prefix"),
        fogon_core::work::domain::AgentProfile::new("claude-code"),
    );
    elsewhere.workspace = other;
    harness.plane.apply_project(elsewhere).await.unwrap();
    let tools = WorkTools::new(harness.plane.clone());
    let run = human_run(&harness, "fogon").await;
    let before = tickets(&harness).await.len();

    // A project of another workspace answers as if it did not exist.
    refused(
        &tools
            .call(&run, &call(&body("Out", Some("elsewhere"))))
            .await,
        "not found",
    );
    // Neither an agent of another workspace nor one not assigned to the project is accepted.
    for agent in ["elsewhere-agent", "ghost", "fogon-agent"] {
        let mut arguments = body("Out", Some("site"));
        arguments["agent"] = json!(agent);
        let reply = tools.call(&run, &call(&arguments)).await;
        assert!(reply.is_error, "{agent}: {}", reply.content);
    }
    // The fields the tool does not define are refused: origin, creator, depth, workspace.
    for (field, value) in [
        ("origin", json!("cli")),
        ("created_by", json!("someone")),
        ("depth", json!(0)),
        ("workspace", json!("other")),
        ("status", json!("done")),
    ] {
        let mut arguments = body("Out", Some("site"));
        arguments[field] = value;
        let reply = tools.call(&run, &call(&arguments)).await;
        assert!(reply.is_error, "{field}: {}", reply.content);
    }
    // And a bad body is refused by the rules of a proposal.
    for arguments in [
        json!({"title": "", "acceptance_criteria": ["x"], "project": "site"}),
        json!({"title": "t", "acceptance_criteria": [], "project": "site"}),
        json!({"title": "t", "project": "site"}),
    ] {
        assert!(tools.call(&run, &call(&arguments)).await.is_error);
    }
    assert_eq!(tickets(&harness).await.len(), before, "nothing was made");
}

#[tokio::test]
async fn a_chain_of_tickets_made_by_agents_stops_at_depth_two() {
    let harness = rig().await;
    set_can_create(&harness, "fogon-agent", Some(CanCreate::Projects)).await;
    let tools = WorkTools::new(harness.plane.clone());

    let human = human_run(&harness, "fogon").await;
    assert!(
        !tools
            .call(&human, &call(&body("One", Some("fogon"))))
            .await
            .is_error
    );
    let one = claim(&harness).await;
    assert_eq!(
        harness
            .plane
            .ticket_by_id(&one.ticket)
            .await
            .unwrap()
            .chain_depth(),
        1
    );
    assert!(
        !tools
            .call(&one, &call(&body("Two", Some("fogon"))))
            .await
            .is_error
    );
    let two = claim(&harness).await;
    assert_eq!(
        harness
            .plane
            .ticket_by_id(&two.ticket)
            .await
            .unwrap()
            .chain_depth(),
        2
    );
    let before = tickets(&harness).await.len();
    refused(
        &tools.call(&two, &call(&body("Three", Some("fogon")))).await,
        "depth",
    );
    assert_eq!(tickets(&harness).await.len(), before, "nothing was made");
}

#[tokio::test]
async fn a_run_makes_at_most_ten_tickets_and_another_run_has_its_own_ten() {
    let harness = rig().await;
    set_can_create(&harness, "fogon-agent", Some(CanCreate::Workspace)).await;
    harness
        .plane
        .set_workspace_key_prefix(
            &WorkspaceName::default(),
            Some(KeyPrefix::new("ACME").expect("prefix")),
        )
        .await
        .unwrap();
    let tools = WorkTools::new(harness.plane.clone());
    let run = human_run(&harness, "fogon").await;
    // Tickets of projects and of the workspace count together.
    for n in 0..10 {
        let project = (n % 2 == 0).then_some("fogon");
        let reply = tools
            .call(&run, &call(&body(&format!("Work {n}"), project)))
            .await;
        assert!(!reply.is_error, "{n}: {}", reply.content);
    }
    let before = tickets(&harness).await.len();
    refused(
        &tools
            .call(&run, &call(&body("Eleven", Some("fogon"))))
            .await,
        "10",
    );
    assert_eq!(tickets(&harness).await.len(), before);

    harness
        .plane
        .post_message(PostMessage {
            project: "site".to_owned(),
            ticket: None,
            text: "more human work".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    // The runs of the made tickets are queued first; claim until the one of `site`.
    let mut other = claim(&harness).await;
    while other.project != "site" {
        other = claim(&harness).await;
    }
    set_can_create(&harness, "site-agent", Some(CanCreate::Workspace)).await;
    assert!(
        !tools
            .call(&other, &call(&body("Its own", Some("site"))))
            .await
            .is_error
    );
}

#[tokio::test]
async fn a_tainted_run_creates_nothing() {
    let harness = rig().await;
    set_can_create(&harness, "fogon-agent", Some(CanCreate::Workspace)).await;
    let tools = WorkTools::new(harness.plane.clone()).reading_outside(["fogon".to_owned()]);
    let run = human_run(&harness, "fogon").await;
    let before = tickets(&harness).await.len();
    refused(
        &tools
            .call(&run, &call(&body("Injected", Some("site"))))
            .await,
        "outside",
    );
    assert_eq!(tickets(&harness).await.len(), before, "nothing was made");

    // A project whose agent reads nothing from outside is not tainted by another one.
    let clean = WorkTools::new(harness.plane.clone()).reading_outside(["site".to_owned()]);
    assert!(
        !clean
            .call(&run, &call(&body("Fine", Some("site"))))
            .await
            .is_error
    );
}

#[tokio::test]
async fn create_ticket_is_not_a_tool_of_a_conversation() {
    use fogon_core::work::application::OpenConversation;
    let harness = rig().await;
    set_can_create(&harness, "fogon-agent", Some(CanCreate::Workspace)).await;
    let tools = WorkTools::new(harness.plane.clone());
    let workspace = WorkspaceName::default();
    let conversation = harness
        .plane
        .open_conversation(
            &workspace,
            OpenConversation {
                agent: named("fogon-agent"),
                project: Some("fogon".to_owned()),
                title: None,
            },
        )
        .await
        .unwrap();
    harness
        .plane
        .post_conversation_message(&workspace, &conversation.id, "hello")
        .await
        .unwrap();
    let task = harness
        .plane
        .claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: true,
        })
        .await
        .unwrap()
        .expect("a turn");
    let reply = tools
        .call(&task.run, &call(&body("From chat", Some("fogon"))))
        .await;
    refused(&reply, "not available in a conversation");
    assert_eq!(tickets(&harness).await.len(), 0);
}
