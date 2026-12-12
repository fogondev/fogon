//! The wire shapes round-trip through JSON back to the domain values.

use super::wire::*;
use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn through_json<T: serde::Serialize + serde::de::DeserializeOwned>(value: &T) -> T {
    serde_json::from_str(&serde_json::to_string(value).expect("to json")).expect("from json")
}

#[test]
fn a_claimed_task_survives_the_wire() {
    let harness = Harness::new();
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello\nbody".to_owned(),
        submission_id: Some("s-1".to_owned()),
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    let back = RunTask::try_from(through_json(&TaskDto::from(&task))).expect("domain");
    assert_eq!(back, task);
}

#[test]
fn a_task_whose_sandbox_image_would_read_as_a_flag_is_refused_by_the_runtime() {
    let harness = Harness::new();
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: Some("s-2".to_owned()),
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    let mut dto = TaskDto::from(&task);
    dto.sandbox_image = Some("--privileged".to_owned());
    assert!(RunTask::try_from(through_json(&dto)).is_err());
    dto.sandbox_image = Some("fogon-sandbox:gpu".to_owned());
    assert!(RunTask::try_from(through_json(&dto)).is_ok());
}

#[test]
fn a_completion_survives_the_wire_and_a_wrong_status_is_refused() {
    let done = Completion::succeeded().delivering(TicketOutcome::Blocked, "need input", &["pr/1"]);
    let back = Completion::try_from(through_json(&CompletionDto::from(&done))).expect("domain");
    assert_eq!(back, done);
    let failed = Completion::failed("boom", "it broke");
    assert_eq!(
        Completion::try_from(through_json(&CompletionDto::from(&failed))).expect("domain"),
        failed
    );
    let mut bad = CompletionDto::from(&done);
    bad.status = "running".to_owned();
    assert!(Completion::try_from(bad).is_err());
}

#[test]
fn an_event_without_a_run_takes_the_run_of_the_path() {
    let dto: EventDto =
        serde_json::from_str(r#"{"seq":1,"at":5,"kind":"text","payload":"hi"}"#).expect("json");
    let event = dto.into_event(&RunId::new("r-1")).expect("event");
    assert_eq!(
        (event.run.as_str(), event.seq, event.kind),
        ("r-1", 1, EventKind::Text)
    );
    let bad: EventDto =
        serde_json::from_str(r#"{"seq":1,"at":5,"kind":"nope","payload":""}"#).expect("json");
    assert!(bad.into_event(&RunId::new("r-1")).is_err());
}

#[test]
fn a_project_with_a_bad_prefix_is_refused() {
    let project = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("p"),
        AgentProfile::new("claude-code"),
    );
    let mut dto = through_json(&ProjectDto::from(&project));
    assert_eq!(Project::try_from(dto.clone()).expect("domain"), project);
    dto.key_prefix = "x".to_owned();
    assert!(Project::try_from(dto).is_err());
}

#[test]
fn a_conversation_and_its_messages_survive_the_wire_and_a_bad_status_is_refused() {
    let conversation = Conversation::open(
        ConversationId::new("c-1"),
        WorkspaceName::default(),
        AgentName::new("helper").expect("agent"),
        Some("fogon".to_owned()),
        "Pricing",
        7,
    )
    .expect("conversation");
    let dto = through_json(&ConversationDto::from(&conversation));
    assert_eq!(
        Conversation::try_from(dto.clone()).expect("domain"),
        conversation
    );
    let mut bad = dto;
    bad.status = "paused".to_owned();
    assert!(Conversation::try_from(bad).is_err());

    let message = NewConversationMessage::new(ConversationId::new("c-1"), Author::Agent, "hi", 9)
        .expect("message")
        .numbered(2);
    let back = ConversationMessage::try_from(through_json(&ConversationMessageDto::from(&message)))
        .expect("domain");
    assert_eq!(back, message);
}

#[test]
fn the_claim_body_carries_talk_and_an_older_body_means_false() {
    let request = ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec![],
        labels: vec![],
        talk: true,
    };
    assert!(through_json(&ClaimBody::from(&request)).talk);
    let old: ClaimBody = serde_json::from_str(r#"{"free_slots":2}"#).expect("old body");
    assert!(!old.talk);
}

#[test]
fn a_ticket_made_by_an_agent_keeps_its_creator_on_the_wire_and_a_human_one_has_none() {
    let harness = Harness::new();
    let human = block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "by a person".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post")
    .ticket;
    let dto = TicketDto::from(&human);
    assert!(
        !serde_json::to_string(&dto).unwrap().contains("creation"),
        "absent for a ticket a person made"
    );
    assert_eq!(Ticket::try_from(through_json(&dto)).unwrap(), human);

    let mut made = human.clone();
    made.origin = Origin::Agent;
    made.creation = Some(Creation {
        agent: AgentName::new("architect").expect("name"),
        run: RunId::new("r1"),
        depth: 2,
    });
    let json = serde_json::to_value(TicketDto::from(&made)).unwrap();
    assert_eq!(json["origin"], "agent");
    assert_eq!(
        json["creation"],
        serde_json::json!({"agent": "architect", "run": "r1", "depth": 2})
    );
    assert_eq!(
        Ticket::try_from(through_json(&TicketDto::from(&made))).unwrap(),
        made
    );
}
