//! Conversations through the use cases (S9, D145): a conversation is not a ticket, so posting to
//! one never creates a ticket nor queues a run.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn name(text: &str) -> AgentName {
    AgentName::new(text).expect("agent name")
}

fn team() -> WorkspaceName {
    WorkspaceName::new("team").expect("name")
}

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

fn request(agent: &str, project: Option<&str>) -> OpenConversation {
    OpenConversation {
        agent: name(agent),
        project: project.map(str::to_owned),
        title: None,
    }
}

fn open(harness: &Harness, agent: &str, project: Option<&str>) -> Conversation {
    block_on(
        harness
            .plane
            .open_conversation(&default(), request(agent, project)),
    )
    .expect("open")
}

fn post(harness: &Harness, id: &ConversationId, text: &str) -> ConversationMessage {
    block_on(
        harness
            .plane
            .post_conversation_message(&default(), id, text),
    )
    .expect("post")
}

/// A second workspace with its own project `crew` and agent `crew-agent`.
fn with_team(harness: &Harness) {
    block_on(harness.plane.create_workspace(team())).expect("workspace");
    let crew = Project::new(
        "crew",
        KeyPrefix::new("CREW").expect("prefix"),
        AgentProfile::new("claude-code"),
    )
    .in_workspace(team());
    block_on(harness.plane.apply_project(crew)).expect("apply");
}

#[test]
fn opening_a_conversation_stores_it_open_with_no_session_and_no_ticket() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", Some("fogon"));
    assert_eq!(opened.workspace, default());
    assert_eq!(opened.project.as_deref(), Some("fogon"));
    assert_eq!(opened.status, ConversationStatus::Open);
    assert_eq!(opened.provider_session, None);
    assert_eq!(opened.title, DEFAULT_CONVERSATION_TITLE);
    assert_eq!(
        (opened.created_at, opened.updated_at),
        (1_000_000, 1_000_000)
    );
    let stored = block_on(harness.plane.conversation_in(&default(), &opened.id)).expect("get");
    assert_eq!(stored, opened);
    assert!(
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .is_empty(),
        "opening a conversation creates no ticket"
    );
}

#[test]
fn a_conversation_of_the_whole_workspace_has_no_project() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", None);
    assert_eq!(opened.project, None);
}

#[test]
fn posting_appends_a_human_message_and_never_creates_a_ticket_or_one_of_the_runs_of_tickets() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", Some("fogon"));
    harness.clock.advance(500);
    let first = post(&harness, &opened.id, "What does the sync do?");
    let second = post(&harness, &opened.id, "And on failure?");
    assert_eq!((first.seq, second.seq), (1, 2));
    assert_eq!(first.author, Author::Human);
    assert_eq!(first.at, 1_000_500);

    assert!(
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .is_empty(),
        "no ticket"
    );
    assert!(
        block_on(harness.store.runs_in(&RunStatus::ALL))
            .expect("runs")
            .is_empty(),
        "no run of a ticket"
    );
    // The turn that answers is T5.2's (see `turns`): one, however many messages wait for it.
    assert_eq!(
        block_on(harness.plane.conversation_turns_in(&default(), &opened.id))
            .expect("turns")
            .len(),
        1
    );
    assert_eq!(harness.waker.wakes(), 1, "a runtime is woken for the turn");

    let touched = block_on(harness.plane.conversation_in(&default(), &opened.id)).expect("get");
    assert_eq!(touched.updated_at, 1_000_500);
}

#[test]
fn the_messages_come_back_in_order_and_page_by_seq() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", Some("fogon"));
    for n in 1..=5 {
        post(&harness, &opened.id, &format!("m{n}"));
    }
    let page = block_on(
        harness
            .plane
            .conversation_messages_in(&default(), &opened.id, 0, 2),
    )
    .expect("page");
    assert_eq!(page.iter().map(|m| m.seq).collect::<Vec<_>>(), [1, 2]);
    let next = block_on(
        harness
            .plane
            .conversation_messages_in(&default(), &opened.id, 2, 10),
    )
    .expect("next");
    assert_eq!(
        next.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        ["m3", "m4", "m5"]
    );
}

#[test]
fn a_blank_or_long_message_is_refused_and_stores_nothing() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", Some("fogon"));
    for text in ["", "  \n", &"x".repeat(MAX_MESSAGE_BYTES + 1)] {
        assert!(matches!(
            block_on(
                harness
                    .plane
                    .post_conversation_message(&default(), &opened.id, text)
            ),
            Err(WorkError::Domain(_))
        ));
    }
    assert!(
        block_on(
            harness
                .plane
                .conversation_messages_in(&default(), &opened.id, 0, 10)
        )
        .expect("messages")
        .is_empty()
    );
}

#[test]
fn an_agent_of_another_workspace_is_refused() {
    let harness = Harness::new();
    with_team(&harness);
    let refused = block_on(
        harness
            .plane
            .open_conversation(&default(), request("crew-agent", None)),
    );
    assert!(matches!(
        refused,
        Err(WorkError::NotFound { kind: "agent", .. })
    ));
}

#[test]
fn a_project_of_another_workspace_is_refused() {
    let harness = Harness::new();
    with_team(&harness);
    let refused = block_on(
        harness
            .plane
            .open_conversation(&default(), request("fogon-agent", Some("crew"))),
    );
    assert!(matches!(
        refused,
        Err(WorkError::NotFound {
            kind: "project",
            ..
        })
    ));
}

#[test]
fn an_agent_not_assigned_to_the_project_is_refused_until_it_is_assigned() {
    let harness = Harness::new();
    block_on(harness.plane.put_agent(Agent::new(
        default(),
        name("helper"),
        AgentProfile::new("claude-code"),
        0,
    )))
    .expect("agent");
    let refused = block_on(
        harness
            .plane
            .open_conversation(&default(), request("helper", Some("fogon"))),
    );
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    // At the workspace level any agent of the workspace may talk.
    open(&harness, "helper", None);
    block_on(
        harness
            .plane
            .assign_agent(&default(), "fogon", &name("helper")),
    )
    .expect("assign");
    open(&harness, "helper", Some("fogon"));
}

#[test]
fn another_workspace_cannot_see_a_conversation_and_lists_only_its_own() {
    let harness = Harness::new();
    with_team(&harness);
    let mine = open(&harness, "fogon-agent", None);
    let theirs = block_on(
        harness
            .plane
            .open_conversation(&team(), request("crew-agent", Some("crew"))),
    )
    .expect("theirs");

    for result in [
        block_on(harness.plane.conversation_in(&team(), &mine.id)).map(|_| ()),
        block_on(
            harness
                .plane
                .post_conversation_message(&team(), &mine.id, "hi"),
        )
        .map(|_| ()),
        block_on(
            harness
                .plane
                .conversation_messages_in(&team(), &mine.id, 0, 5),
        )
        .map(|_| ()),
        block_on(harness.plane.close_conversation(&team(), &mine.id)).map(|_| ()),
        block_on(
            harness
                .plane
                .record_provider_session(&team(), &mine.id, "s1"),
        )
        .map(|_| ()),
    ] {
        assert!(
            matches!(
                result,
                Err(WorkError::NotFound {
                    kind: "conversation",
                    ..
                })
            ),
            "{result:?}"
        );
    }
    let listed = block_on(harness.plane.conversations_in(
        &team(),
        &ConversationFilter::default(),
        50,
    ))
    .expect("list");
    assert_eq!(listed, [theirs]);
    let untouched = block_on(harness.plane.conversation_in(&default(), &mine.id)).expect("mine");
    assert_eq!(
        untouched, mine,
        "nothing the other workspace tried changed it"
    );
}

#[test]
fn the_list_filters_by_agent_and_project_and_puts_the_latest_first() {
    let harness = Harness::new();
    block_on(harness.plane.put_agent(Agent::new(
        default(),
        name("helper"),
        AgentProfile::new("claude-code"),
        0,
    )))
    .expect("agent");
    let a = open(&harness, "fogon-agent", Some("fogon"));
    harness.clock.advance(10);
    let b = open(&harness, "helper", None);
    harness.clock.advance(10);
    post(&harness, &a.id, "bump");

    let all = block_on(harness.plane.conversations_in(
        &default(),
        &ConversationFilter::default(),
        50,
    ))
    .expect("all");
    assert_eq!(
        all.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
        [a.id.clone(), b.id.clone()],
        "the one with the latest message is first"
    );
    let by_agent = block_on(harness.plane.conversations_in(
        &default(),
        &ConversationFilter {
            agent: Some(name("helper")),
            project: None,
        },
        50,
    ))
    .expect("by agent");
    assert_eq!(by_agent.len(), 1);
    assert_eq!(by_agent[0].id, b.id);
    let by_project = block_on(harness.plane.conversations_in(
        &default(),
        &ConversationFilter {
            agent: None,
            project: Some("fogon".to_owned()),
        },
        50,
    ))
    .expect("by project");
    assert_eq!(by_project.len(), 1);
    assert_eq!(by_project[0].id, a.id);
}

#[test]
fn closing_stops_messages_but_keeps_the_thread_readable_and_is_idempotent() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", Some("fogon"));
    post(&harness, &opened.id, "one");
    harness.clock.advance(7);
    let closed = block_on(harness.plane.close_conversation(&default(), &opened.id)).expect("close");
    assert_eq!(closed.status, ConversationStatus::Closed);
    assert_eq!(closed.updated_at, 1_000_007);
    harness.clock.advance(7);
    let again = block_on(harness.plane.close_conversation(&default(), &opened.id)).expect("again");
    assert_eq!(again, closed, "closing twice changes nothing");

    let refused = block_on(
        harness
            .plane
            .post_conversation_message(&default(), &opened.id, "two"),
    );
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    let thread = block_on(
        harness
            .plane
            .conversation_messages_in(&default(), &opened.id, 0, 10),
    )
    .expect("thread");
    assert_eq!(thread.len(), 1);
}

#[test]
fn the_runtime_records_the_provider_session_and_a_bad_one_is_refused() {
    let harness = Harness::new();
    let opened = open(&harness, "fogon-agent", None);
    let recorded = block_on(harness.plane.record_provider_session(
        &default(),
        &opened.id,
        "sess-1",
    ))
    .expect("record");
    assert_eq!(recorded.provider_session.as_deref(), Some("sess-1"));
    let bad = block_on(
        harness
            .plane
            .record_provider_session(&default(), &opened.id, "has space"),
    );
    assert!(matches!(bad, Err(WorkError::Domain(_))), "{bad:?}");
    let stored = block_on(harness.plane.conversation_in(&default(), &opened.id)).expect("get");
    assert_eq!(stored.provider_session.as_deref(), Some("sess-1"));
}

#[test]
fn the_ticket_chat_still_creates_a_ticket_and_a_run() {
    let harness = Harness::new();
    let posted = block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the bug".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    assert!(posted.created && posted.run.is_some());
}
