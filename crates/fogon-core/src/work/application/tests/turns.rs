//! The turns of a conversation (S9, D145, T5.2): posting queues one turn, the runtime claims it
//! like a run, the session is kept for the next turn, the reply lands in the thread, and the runs
//! of tickets stay as they were.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

const RUNTIME: &str = "rt";

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

fn claim_request() -> ClaimRequest {
    ClaimRequest {
        runtime: RUNTIME.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: true,
    }
}

fn open(harness: &Harness) -> Conversation {
    block_on(harness.plane.open_conversation(
        &default(),
        OpenConversation {
            agent: AgentName::new("fogon-agent").expect("agent"),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .expect("open")
}

fn post(harness: &Harness, id: &ConversationId, text: &str) {
    block_on(
        harness
            .plane
            .post_conversation_message(&default(), id, text),
    )
    .expect("post");
}

fn turns(harness: &Harness, id: &ConversationId) -> Vec<Run> {
    block_on(harness.plane.conversation_turns_in(&default(), id)).expect("turns")
}

fn claim(harness: &Harness) -> RunTask {
    block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("a task")
}

fn reply(session: &str, text: &str) -> Completion {
    let mut done = Completion::succeeded();
    done.outcome.session = Some(session.to_owned());
    done.result = Some(TicketResult {
        summary: text.to_owned(),
        pull_requests: Vec::new(),
    });
    done
}

fn thread(harness: &Harness, id: &ConversationId) -> Vec<(Author, String)> {
    block_on(
        harness
            .plane
            .conversation_messages_in(&default(), id, 0, 100),
    )
    .expect("thread")
    .into_iter()
    .map(|m| (m.author, m.text))
    .collect()
}

#[test]
fn posting_queues_one_turn_and_a_message_while_it_runs_queues_no_second_one() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "What does the sync do?");
    let queued = turns(&harness, &conversation.id);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].status, RunStatus::Queued);
    assert_eq!(queued[0].conversation.as_ref(), Some(&conversation.id));
    assert_eq!(harness.waker.wakes(), 1, "a runtime is woken for the turn");

    post(&harness, &conversation.id, "And on failure?");
    assert_eq!(turns(&harness, &conversation.id).len(), 1, "still queued");

    let task = claim(&harness);
    post(&harness, &conversation.id, "While you claim it");
    block_on(harness.plane.start(&task.run.id, RUNTIME)).expect("start");
    post(&harness, &conversation.id, "While it runs");
    let all = turns(&harness, &conversation.id);
    assert_eq!(all.len(), 1, "one turn at a time per conversation");
    assert_eq!(all[0].status, RunStatus::Running);

    assert!(
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .is_empty(),
        "a turn is no ticket"
    );
    assert!(
        block_on(harness.store.runs_in(&RunStatus::ALL))
            .expect("runs")
            .is_empty(),
        "and none of the runs of tickets"
    );
}

#[test]
fn the_claim_gives_the_talk_task_with_the_messages_and_no_session_on_the_first_turn() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "first");
    post(&harness, &conversation.id, "second");
    let task = claim(&harness);
    assert_eq!(task.run.conversation.as_ref(), Some(&conversation.id));
    assert_eq!(task.run.status, RunStatus::Claimed);
    assert_eq!(task.project.name, "fogon");
    assert_eq!(
        task.agent.as_ref().map(AgentName::as_str),
        Some("fogon-agent")
    );
    assert_eq!(
        task.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(task.session, None);
    assert!(task.prompt.system.contains("This is a conversation"));
    assert!(
        !task
            .prompt
            .system
            .contains("`deliver_result` (call it once")
    );
    assert!(task.guardrails.before_done.is_empty());
    assert!(task.guardrails.before_start.is_empty());
}

#[test]
fn the_session_of_the_first_turn_is_resumed_by_the_second_and_the_reply_is_in_the_thread() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "first question");
    let first = claim(&harness);
    block_on(harness.plane.start(&first.run.id, RUNTIME)).expect("start");
    let closed = block_on(harness.plane.complete(
        &first.run.id,
        RUNTIME,
        reply("sess-1", "first answer"),
    ))
    .expect("complete");
    assert_eq!(closed.status, RunStatus::Succeeded);
    assert_eq!(closed.session_out.as_deref(), Some("sess-1"));

    let stored =
        block_on(harness.plane.conversation_in(&default(), &conversation.id)).expect("get");
    assert_eq!(stored.provider_session.as_deref(), Some("sess-1"));
    assert_eq!(
        thread(&harness, &conversation.id),
        [
            (Author::Human, "first question".to_owned()),
            (Author::Agent, "first answer".to_owned())
        ]
    );
    assert!(
        block_on(harness.plane.claim_once(&claim_request()))
            .expect("claim")
            .is_none(),
        "nobody wrote after the turn: no new turn"
    );

    post(&harness, &conversation.id, "second question");
    let second = claim(&harness);
    assert_eq!(second.session.as_deref(), Some("sess-1"));
    assert_eq!(second.run.session_in.as_deref(), Some("sess-1"));
    assert_eq!(
        second
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["second question"],
        "only what the person wrote since: the agent's own reply is in its session"
    );
}

#[test]
fn a_message_that_arrived_during_a_turn_queues_the_next_one_when_it_ends() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "a");
    let task = claim(&harness);
    block_on(harness.plane.start(&task.run.id, RUNTIME)).expect("start");
    post(&harness, &conversation.id, "b, while it runs");
    block_on(
        harness
            .plane
            .complete(&task.run.id, RUNTIME, reply("sess-1", "about a")),
    )
    .expect("complete");
    let all = turns(&harness, &conversation.id);
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].status, RunStatus::Queued);
    let next = claim(&harness);
    assert_eq!(
        next.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["b, while it runs"]
    );
}

#[test]
fn a_turn_that_fails_tells_the_person_and_keeps_no_session_it_did_not_get() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "a");
    let task = claim(&harness);
    block_on(harness.plane.start(&task.run.id, RUNTIME)).expect("start");
    block_on(harness.plane.complete(
        &task.run.id,
        RUNTIME,
        Completion::failed("agent_failed", "boom"),
    ))
    .expect("complete");
    let line = thread(&harness, &conversation.id).pop().expect("a line");
    assert_eq!(line.0, Author::Agent);
    assert!(
        line.1.contains("agent_failed") && line.1.contains("boom"),
        "{}",
        line.1
    );
    let stored =
        block_on(harness.plane.conversation_in(&default(), &conversation.id)).expect("get");
    assert_eq!(stored.provider_session, None);
}

#[test]
fn a_conversation_of_the_whole_workspace_takes_no_message_yet() {
    let harness = Harness::new();
    let opened = block_on(harness.plane.open_conversation(
        &default(),
        OpenConversation {
            agent: AgentName::new("fogon-agent").expect("agent"),
            project: None,
            title: None,
        },
    ))
    .expect("open");
    let refused = block_on(harness.plane.post_conversation_message(
        &default(),
        &opened.id,
        "hello",
    ));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    assert!(
        thread(&harness, &opened.id).is_empty(),
        "nothing was stored"
    );
}

#[test]
fn closing_ends_the_queued_turn_and_a_closed_conversation_takes_no_reply() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "a");
    block_on(
        harness
            .plane
            .close_conversation(&default(), &conversation.id),
    )
    .expect("close");
    assert_eq!(
        turns(&harness, &conversation.id)[0].status,
        RunStatus::Cancelled
    );
    assert!(
        block_on(harness.plane.claim_once(&claim_request()))
            .expect("claim")
            .is_none()
    );
}

#[test]
fn a_claimed_turn_whose_lease_lapses_goes_back_and_a_lost_one_tells_the_person() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "a");
    let task = claim(&harness);
    harness.clock.advance(LEASE_TTL_MS + 1);
    let swept = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!(swept.requeued, std::slice::from_ref(&task.run.id));
    assert_eq!(
        turns(&harness, &conversation.id)[0].status,
        RunStatus::Queued
    );

    let again = claim(&harness);
    block_on(harness.plane.start(&again.run.id, RUNTIME)).expect("start");
    harness.clock.advance(LEASE_TTL_MS + 1);
    let swept = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!(swept.lost, std::slice::from_ref(&again.run.id));
    let line = thread(&harness, &conversation.id).pop().expect("a line");
    assert!(line.1.contains("runtime_lost"), "{}", line.1);
}

#[test]
fn a_heartbeat_renews_the_lease_of_a_turn_and_events_are_acknowledged() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "a");
    let task = claim(&harness);
    block_on(harness.plane.start(&task.run.id, RUNTIME)).expect("start");
    let beat = block_on(harness.plane.heartbeat(RUNTIME)).expect("heartbeat");
    assert_eq!(beat.renewed, std::slice::from_ref(&task.run.id));
    let ack = block_on(harness.plane.append_events(
        &task.run.id,
        RUNTIME,
        &[RunEvent::new(
            task.run.id.clone(),
            1,
            5,
            EventKind::Text,
            "hi",
        )],
    ))
    .expect("events");
    assert_eq!((ack.acked_seq, ack.cancel), (1, false));
}

#[test]
fn the_runs_of_tickets_are_as_they_were_next_to_a_conversation() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "a");
    let posted = block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the sync".to_owned(),
        submission_id: None,
        origin: Origin::Api,
    }))
    .expect("ticket");
    let talk = claim(&harness);
    assert_eq!(
        talk.run.conversation.as_ref(),
        Some(&conversation.id),
        "the person waits"
    );
    let work = claim(&harness);
    assert_eq!(work.run.conversation, None);
    assert_eq!(work.ticket.key, posted.ticket.key);
    assert_eq!(work.ticket.status, TicketStatus::InProgress);
    let stats = block_on(harness.plane.stats()).expect("stats");
    assert_eq!(
        stats.iter().map(|p| p.runs).sum::<u64>(),
        1,
        "stats count the ticket's run only"
    );
}

#[test]
fn a_runtime_that_does_not_talk_never_gets_a_turn() {
    let harness = Harness::new();
    let conversation = open(&harness);
    post(&harness, &conversation.id, "hello");

    // The turn is queued, but an older runtime would run it as work with the project's guard.
    let mut old = claim_request();
    old.talk = false;
    assert!(
        block_on(harness.plane.claim_once(&old))
            .expect("claim")
            .is_none()
    );

    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("the turn");
    assert!(task.run.is_turn());
}
