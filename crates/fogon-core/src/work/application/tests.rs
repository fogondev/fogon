//! The use cases through their public interface, over the in-memory store and the doubles.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn text_event(run: &str, seq: u64) -> RunEvent {
    RunEvent::new(RunId::new(run), seq, 0, EventKind::Text, "hi")
}

fn claim(runtime: &str) -> ClaimRequest {
    ClaimRequest {
        runtime: runtime.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }
}

fn first_message(harness: &Harness, text: &str, submission: Option<&str>) -> Posted {
    let post = PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: text.to_owned(),
        submission_id: submission.map(str::to_owned),
        origin: Origin::Chat,
    };
    block_on(harness.plane.post_message(post)).expect("post")
}

fn run_of(harness: &Harness, key: &str) -> Run {
    let runs = block_on(harness.plane.runs(&key.parse().expect("key"))).expect("runs");
    runs.into_iter().last().expect("a run")
}

fn complete_ok(harness: &Harness, run: &Run) -> Run {
    block_on(
        harness
            .plane
            .complete(&run.id, "rt", Completion::succeeded()),
    )
    .expect("complete")
}

fn claimed_and_started(harness: &Harness) -> (Run, Ticket) {
    let task = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    block_on(harness.plane.start(&task.run.id, "rt")).expect("start");
    (task.run, task.ticket)
}

#[test]
fn the_first_message_creates_the_ticket_and_queues_a_run() {
    let harness = Harness::new();
    let posted = first_message(&harness, "Fix the login\nit fails on Safari", Some("s-1"));
    assert!(posted.created && !posted.replayed);
    assert_eq!(posted.ticket.key.to_string(), "FOGO-1");
    assert_eq!(posted.ticket.title, "Fix the login");
    assert_eq!(posted.ticket.status, TicketStatus::Todo);
    assert_eq!(posted.message.seq, 1);
    let run = posted.run.expect("a run");
    assert_eq!((run.status, run.attempt), (RunStatus::Queued, 1));
    assert_eq!(harness.waker.wakes(), 1);
}

#[test]
fn the_same_submission_never_posts_twice() {
    let harness = Harness::new();
    let first = first_message(&harness, "hello", Some("s-1"));
    let again = first_message(&harness, "hello", Some("s-1"));
    assert!(again.replayed && !again.created);
    assert_eq!(again.ticket.key, first.ticket.key);
    assert_eq!(again.message.id, first.message.id);
    assert!(again.run.is_none());
    let other = first_message(&harness, "second chat", Some("s-2"));
    assert_eq!(other.ticket.key.to_string(), "FOGO-2");
}

#[test]
fn a_message_on_a_ticket_continues_its_thread() {
    let harness = Harness::new();
    let first = first_message(&harness, "hello", None);
    let key = first.ticket.key.clone();
    let (run, _) = claimed_and_started(&harness);
    complete_ok(&harness, &run);
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::InReview);
    let reply = PostMessage {
        project: "fogon".to_owned(),
        ticket: Some(key.clone()),
        text: "and also this".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    let posted = block_on(harness.plane.post_message(reply)).expect("reply");
    assert!(!posted.created);
    assert_eq!(
        (posted.message.seq, posted.ticket.status),
        (2, TicketStatus::Todo)
    );
    assert_eq!(posted.run.expect("run").attempt, 1);
}

#[test]
fn the_first_message_of_an_empty_chat_titles_it_and_a_titled_ticket_keeps_its_title() {
    let harness = Harness::new();
    let chat = block_on(harness.plane.create_ticket(CreateTicket {
        project: "fogon".to_owned(),
        title: "New chat".to_owned(),
        description: String::new(),
        origin: Origin::Chat,
        send_to_work: false,
    }))
    .expect("chat");
    let say = |text: &str| {
        block_on(harness.plane.post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: Some(chat.ticket.key.clone()),
            text: text.to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        }))
        .expect("message")
    };
    let first = say("Fix the login\nit fails on Safari");
    assert_eq!(first.ticket.title, "Fix the login");
    let stored = block_on(harness.plane.ticket(&chat.ticket.key)).expect("ticket");
    assert_eq!(stored.title, "Fix the login");
    let second = say("another thing");
    assert_eq!(second.ticket.title, "Fix the login");
}

#[test]
fn a_message_while_the_agent_works_queues_one_follow_up_and_the_ticket_ends_in_todo() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    let post = |text: &str| PostMessage {
        project: "fogon".to_owned(),
        ticket: Some(key.clone()),
        text: text.to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    let during = block_on(harness.plane.post_message(post("wait, also"))).expect("post");
    assert!(during.run.is_some());
    assert_eq!(during.ticket.status, TicketStatus::InProgress);
    let more = block_on(harness.plane.post_message(post("and this"))).expect("post");
    assert!(more.run.is_none(), "a queued run already covers it");
    complete_ok(&harness, &run);
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(
        ticket.status,
        TicketStatus::Todo,
        "the follow-up waits for a runtime"
    );
}

#[test]
fn a_message_on_a_cancelled_ticket_is_refused() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    block_on(harness.plane.cancel_ticket(&key)).expect("cancel");
    let post = PostMessage {
        project: "fogon".to_owned(),
        ticket: Some(key),
        text: "again".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    let error = block_on(harness.plane.post_message(post)).unwrap_err();
    assert!(matches!(
        error,
        WorkError::Domain(DomainError::TicketTransition { .. })
    ));
}

#[test]
fn an_unknown_project_or_ticket_is_not_found() {
    let harness = Harness::new();
    let mut post = PostMessage {
        project: "nope".to_owned(),
        ticket: None,
        text: "x".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    assert!(matches!(
        block_on(harness.plane.post_message(post.clone())),
        Err(WorkError::NotFound { .. })
    ));
    post.project = "fogon".to_owned();
    post.ticket = Some("FOGO-99".parse().expect("key"));
    assert!(matches!(
        block_on(harness.plane.post_message(post)),
        Err(WorkError::NotFound { .. })
    ));
}

#[test]
fn a_ticket_created_in_the_backlog_waits_until_it_is_sent_to_work() {
    let harness = Harness::new();
    let create = CreateTicket {
        project: "fogon".to_owned(),
        title: "later".to_owned(),
        description: "some day".to_owned(),
        origin: Origin::Cli,
        send_to_work: false,
    };
    let ticket = block_on(harness.plane.create_ticket(create))
        .expect("create")
        .ticket;
    assert_eq!(ticket.status, TicketStatus::Backlog);
    assert!(
        block_on(harness.plane.claim_once(&claim("rt")))
            .expect("claim")
            .is_none()
    );
    let run = block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");
    assert_eq!(run.status, RunStatus::Queued);
    let ticket = block_on(harness.plane.ticket(&ticket.key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Todo);
    let again = block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue twice");
    assert_eq!(again.id, run.id, "a ticket never has two queued runs");
}

#[test]
fn claiming_hands_a_task_and_moves_the_ticket_to_in_progress() {
    let harness = Harness::new();
    let posted = first_message(&harness, "hello", None);
    let task = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    assert_eq!(task.run.status, RunStatus::Claimed);
    assert_eq!(task.ticket.status, TicketStatus::InProgress);
    assert_eq!(task.messages.len(), 1);
    assert_eq!(task.messages[0].text, "hello");
    assert_eq!(task.lease.runtime, "rt");
    assert_eq!(task.project.name, "fogon");
    assert_eq!(task.session, None);
    assert_eq!(task.ticket.id, posted.ticket.id);
    assert!(
        block_on(harness.plane.claim_once(&claim("rt2")))
            .expect("claim")
            .is_none()
    );
}

#[test]
fn a_second_turn_sees_only_the_new_messages_and_resumes_the_session() {
    let harness = Harness::new();
    let key = first_message(&harness, "one", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    let events = [RunEvent::new(
        run.id.clone(),
        1,
        0,
        EventKind::Session,
        "sess-1",
    )];
    block_on(harness.plane.append_events(&run.id, "rt", &events)).expect("events");
    complete_ok(&harness, &run);
    let post = PostMessage {
        project: "fogon".to_owned(),
        ticket: Some(key),
        text: "two".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    block_on(harness.plane.post_message(post)).expect("post");
    let task = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    assert_eq!(
        task.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        vec!["two"]
    );
    assert_eq!(task.session.as_deref(), Some("sess-1"));
    block_on(harness.plane.cancel_ticket(&task.ticket.key)).expect("cancel");
    let late = block_on(harness.plane.start(&task.run.id, "rt")).unwrap_err();
    assert!(
        matches!(late, WorkError::LeaseLost { .. }),
        "a cancelled claimed run is no longer the runtime's"
    );
}

#[test]
fn start_needs_the_live_owner() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let task = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    let stranger = block_on(harness.plane.start(&task.run.id, "other")).unwrap_err();
    assert!(matches!(stranger, WorkError::LeaseLost { .. }));
    harness.clock.advance(LEASE_TTL_MS);
    let late = block_on(harness.plane.start(&task.run.id, "rt")).unwrap_err();
    assert!(matches!(late, WorkError::LeaseLost { .. }));
}

#[test]
fn start_marks_the_messages_as_seen() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    claimed_and_started(&harness);
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.consumed_messages, 1);
}

#[test]
fn heartbeat_renews_leases_and_reports_cancellations() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    harness.clock.advance(HEARTBEAT_MS);
    let reply = block_on(harness.plane.heartbeat("rt")).expect("hb");
    assert_eq!(
        (reply.renewed, reply.cancel.len(), reply.lost.len()),
        (vec![run.id.clone()], 0, 0)
    );
    let renewed = block_on(harness.plane.run(&run.id)).expect("run");
    assert_eq!(
        renewed.lease.expect("lease").expires_at,
        harness.clock.now() + LEASE_TTL_MS
    );
    block_on(harness.plane.cancel_ticket(&key)).expect("cancel");
    let reply = block_on(harness.plane.heartbeat("rt")).expect("hb");
    assert_eq!(reply.cancel, vec![run.id]);
}

#[test]
fn a_heartbeat_after_the_expiry_reports_the_run_lost() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    harness.clock.advance(LEASE_TTL_MS + 1);
    let reply = block_on(harness.plane.heartbeat("rt")).expect("hb");
    assert_eq!((reply.renewed.len(), reply.lost), (0, vec![run.id]));
}

#[test]
fn events_are_taken_in_order_and_renew_the_lease() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    harness.clock.advance(5_000);
    let ack = block_on(harness.plane.append_events(
        &run.id,
        "rt",
        &[text_event("r", 1), text_event("r", 2)],
    ));
    let ack = ack.expect("ack");
    assert_eq!((ack.acked_seq, ack.cancel), (2, false));
    let replay = block_on(harness.plane.append_events(
        &run.id,
        "rt",
        &[text_event("r", 2), text_event("r", 3)],
    ))
    .expect("replay");
    assert_eq!(replay.acked_seq, 3);
    let stored = block_on(harness.plane.run_events(&run.id, 0, 100)).expect("events");
    assert_eq!(
        stored.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    let renewed = block_on(harness.plane.run(&run.id)).expect("run");
    assert_eq!(
        renewed.lease.expect("lease").expires_at,
        harness.clock.now() + LEASE_TTL_MS
    );
}

#[test]
fn a_gap_in_events_is_refused_with_the_expected_seq() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    block_on(
        harness
            .plane
            .append_events(&run.id, "rt", &[text_event("r", 1)]),
    )
    .expect("ack");
    let error = block_on(
        harness
            .plane
            .append_events(&run.id, "rt", &[text_event("r", 4)]),
    )
    .unwrap_err();
    assert_eq!(
        error,
        WorkError::Domain(DomainError::SeqGap { expected_seq: 2 })
    );
    let stored = block_on(harness.plane.run_events(&run.id, 0, 100)).expect("events");
    assert_eq!(stored.len(), 1, "a refused batch stores nothing");
}

#[test]
fn events_of_a_run_the_caller_does_not_hold_are_refused() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    let error = block_on(
        harness
            .plane
            .append_events(&run.id, "other", &[text_event("r", 1)]),
    )
    .unwrap_err();
    assert!(matches!(error, WorkError::LeaseLost { .. }));
}

#[test]
fn a_cancel_request_rides_the_events_reply() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    block_on(harness.plane.cancel_ticket(&key)).expect("cancel");
    let ack = block_on(
        harness
            .plane
            .append_events(&run.id, "rt", &[text_event("r", 1)]),
    )
    .expect("ack");
    assert!(ack.cancel);
}

#[test]
fn a_session_event_pins_the_session_to_the_runtime() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    let event = RunEvent::new(run.id.clone(), 1, 0, EventKind::Session, "sess-9");
    block_on(harness.plane.append_events(&run.id, "rt", &[event])).expect("ack");
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(
        ticket.session,
        Some(TicketSession {
            id: "sess-9".to_owned(),
            runtime: "rt".to_owned()
        })
    );
}

#[test]
fn complete_moves_the_ticket_by_the_outcome() {
    let cases = [
        (Completion::succeeded(), TicketStatus::InReview),
        (
            Completion::succeeded().delivering(TicketOutcome::Done, "answer", &[]),
            TicketStatus::Done,
        ),
        (
            Completion::succeeded().delivering(TicketOutcome::Review, "pr", &["https://x/pr/1"]),
            TicketStatus::InReview,
        ),
        (
            Completion::succeeded().delivering(TicketOutcome::Blocked, "question", &[]),
            TicketStatus::Blocked,
        ),
        (
            Completion::failed("boom", "it broke"),
            TicketStatus::Blocked,
        ),
    ];
    for (completion, expected) in cases {
        let harness = Harness::new();
        let key = first_message(&harness, "hello", None).ticket.key;
        let (run, _) = claimed_and_started(&harness);
        let finished =
            block_on(harness.plane.complete(&run.id, "rt", completion)).expect("complete");
        assert!(finished.status.is_final());
        let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
        assert_eq!(ticket.status, expected);
    }
}

#[test]
fn a_delivery_is_kept_on_the_ticket() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    let completion =
        Completion::succeeded().delivering(TicketOutcome::Review, "done it", &["https://x/pr/1"]);
    block_on(harness.plane.complete(&run.id, "rt", completion)).expect("complete");
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    let result = ticket.result.expect("result");
    assert_eq!(
        (result.summary.as_str(), result.pull_requests.len()),
        ("done it", 1)
    );
}

#[test]
fn complete_needs_the_live_owner_and_happens_once() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    assert!(matches!(
        block_on(
            harness
                .plane
                .complete(&run.id, "other", Completion::succeeded())
        ),
        Err(WorkError::LeaseLost { .. })
    ));
    complete_ok(&harness, &run);
    assert!(matches!(
        block_on(
            harness
                .plane
                .complete(&run.id, "rt", Completion::succeeded())
        ),
        Err(WorkError::LeaseLost { .. })
    ));
}

#[test]
fn a_run_cancelled_by_the_runtime_blocks_the_ticket_unless_the_ticket_was_cancelled() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    block_on(harness.plane.cancel_ticket(&key)).expect("cancel");
    block_on(
        harness
            .plane
            .complete(&run.id, "rt", Completion::cancelled()),
    )
    .expect("complete");
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Cancelled);
    let after = block_on(harness.plane.run(&run.id)).expect("run");
    assert_eq!(after.status, RunStatus::Cancelled);
}

#[test]
fn cancelling_a_ticket_cancels_its_queued_run_at_once() {
    let harness = Harness::new();
    let posted = first_message(&harness, "hello", None);
    let ticket = block_on(harness.plane.cancel_ticket(&posted.ticket.key)).expect("cancel");
    assert_eq!(ticket.status, TicketStatus::Cancelled);
    let run = run_of(&harness, "FOGO-1");
    assert_eq!(run.status, RunStatus::Cancelled);
    assert!(
        block_on(harness.plane.claim_once(&claim("rt")))
            .expect("claim")
            .is_none()
    );
}

#[test]
fn cancelling_a_done_ticket_is_a_domain_error() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    block_on(harness.plane.complete(
        &run.id,
        "rt",
        Completion::succeeded().delivering(TicketOutcome::Done, "x", &[]),
    ))
    .expect("complete");
    assert!(matches!(
        block_on(harness.plane.cancel_ticket(&key)),
        Err(WorkError::Domain(_))
    ));
}

#[test]
fn move_ticket_follows_the_table() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    complete_ok(&harness, &run);
    let done = block_on(harness.plane.move_ticket(&key, TicketStatus::Done)).expect("done");
    assert_eq!(done.status, TicketStatus::Done);
    let refused = block_on(harness.plane.move_ticket(&key, TicketStatus::InReview)).unwrap_err();
    assert!(matches!(
        refused,
        WorkError::Domain(DomainError::TicketTransition { .. })
    ));
}

#[test]
fn the_claim_respects_the_project_limit_and_frees_up_on_complete() {
    let harness = Harness::new();
    first_message(&harness, "one", None);
    first_message(&harness, "two", None);
    let first = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    assert_eq!(first.ticket.key.to_string(), "FOGO-1");
    assert!(
        block_on(harness.plane.claim_once(&claim("rt")))
            .expect("claim")
            .is_none(),
        "one at a time per project"
    );
    block_on(harness.plane.start(&first.run.id, "rt")).expect("start");
    complete_ok(&harness, &first.run);
    let second = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    assert_eq!(second.ticket.key.to_string(), "FOGO-2");
}

#[test]
fn the_sweep_requeues_a_claimed_run_and_fails_it_after_three_attempts() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    for attempt in 1..=MAX_ATTEMPTS {
        let task = block_on(harness.plane.claim_once(&claim("rt")))
            .expect("claim")
            .expect("task");
        assert_eq!(task.run.attempt, attempt);
        harness.clock.advance(LEASE_TTL_MS);
        let report = block_on(harness.plane.sweep_leases()).expect("sweep");
        if attempt < MAX_ATTEMPTS {
            assert_eq!(report.requeued, vec![task.run.id.clone()]);
            let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
            assert_eq!(
                ticket.status,
                TicketStatus::InProgress,
                "the ticket waits with its run"
            );
        } else {
            assert_eq!(report.failed, vec![task.run.id.clone()]);
        }
    }
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Blocked);
    let run = run_of(&harness, "FOGO-1");
    assert_eq!((run.status, run.attempt), (RunStatus::Failed, 3));
}

#[test]
fn the_sweep_loses_a_running_run_blocks_the_ticket_and_records_a_problem() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    block_on(
        harness
            .plane
            .append_events(&run.id, "rt", &[text_event("r", 1)]),
    )
    .expect("ack");
    harness.clock.advance(LEASE_TTL_MS);
    let report = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!(report.lost, vec![run.id.clone()]);
    let after = block_on(harness.plane.run(&run.id)).expect("run");
    assert_eq!(after.status, RunStatus::Lost);
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Blocked);
    let events = block_on(harness.plane.run_events(&run.id, 0, 100)).expect("events");
    let last = events.last().expect("event");
    assert_eq!((last.kind, last.seq), (EventKind::Problem, 2));
    assert!(
        harness
            .bus
            .events()
            .iter()
            .any(|e| matches!(e, DomainEvent::ProblemReported { .. }))
    );
    let late = block_on(
        harness
            .plane
            .complete(&run.id, "rt", Completion::succeeded()),
    )
    .unwrap_err();
    assert!(
        matches!(late, WorkError::LeaseLost { .. }),
        "a runtime that returns late is told so"
    );
}

#[test]
fn retry_lost_queues_the_next_attempt() {
    let harness = Harness::with_profile(|profile| profile.retry_lost = true);
    let key = first_message(&harness, "hello", None).ticket.key;
    let (run, _) = claimed_and_started(&harness);
    harness.clock.advance(LEASE_TTL_MS);
    let report = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!((report.lost.len(), report.retried.len()), (1, 1));
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::InProgress);
    let task = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("claim")
        .expect("task");
    assert_eq!((task.run.attempt, task.run.id != run.id), (2, true));
}

#[test]
fn the_sweep_leaves_live_leases_alone() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    claimed_and_started(&harness);
    harness.clock.advance(LEASE_TTL_MS - 1);
    let report = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!(report, SweepReport::default());
}

#[test]
fn the_watchdog_asks_an_overdue_run_to_stop_once() {
    let harness = Harness::with_profile(|profile| profile.limits_minutes = Some(10));
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    for _ in 0..32 {
        harness.clock.advance(HEARTBEAT_MS * 2);
        block_on(harness.plane.heartbeat("rt")).expect("hb");
    }
    harness.clock.advance(1);
    let report = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!(report.cancel_requested, vec![run.id.clone()]);
    let again = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert!(again.cancel_requested.is_empty());
    let after = block_on(harness.plane.run(&run.id)).expect("run");
    assert!(after.cancel_requested);
}

#[test]
fn the_read_models_list_tickets_threads_runs_and_events() {
    let harness = Harness::new();
    let key = first_message(&harness, "hello", None).ticket.key;
    first_message(&harness, "other", None);
    let (run, _) = claimed_and_started(&harness);
    block_on(
        harness
            .plane
            .append_events(&run.id, "rt", &[text_event("r", 1), text_event("r", 2)]),
    )
    .expect("ack");
    let all = block_on(harness.plane.tickets(&TicketFilter::default(), 50)).expect("tickets");
    assert_eq!(all.len(), 2);
    let todo = block_on(harness.plane.tickets(
        &TicketFilter {
            status: Some(TicketStatus::Todo),
            ..TicketFilter::default()
        },
        50,
    ))
    .expect("todo");
    assert_eq!(todo.len(), 1);
    let thread = block_on(harness.plane.thread(&key, 0, 50)).expect("thread");
    assert_eq!(thread.len(), 1);
    assert_eq!(block_on(harness.plane.runs(&key)).expect("runs").len(), 1);
    let after = block_on(harness.plane.run_events(&run.id, 1, 50)).expect("events");
    assert_eq!(after.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2]);
}

#[test]
fn domain_events_tell_the_story_in_order() {
    let harness = Harness::new();
    first_message(&harness, "hello", None);
    let (run, _) = claimed_and_started(&harness);
    complete_ok(&harness, &run);
    let kinds: Vec<&str> = harness.bus.events().iter().map(DomainEvent::name).collect();
    assert_eq!(
        kinds,
        vec![
            "ticket.created",
            "message.added",
            "run.queued",
            "ticket.status_changed",
            "run.started",
            "ticket.status_changed",
            "run.finished",
        ]
    );
}

#[test]
fn applying_a_project_rejects_a_taken_prefix_and_a_changed_one_with_tickets() {
    let harness = Harness::new();
    let other = Project::new(
        "other",
        KeyPrefix::new("FOGO").expect("p"),
        AgentProfile::new("claude-code"),
    );
    assert!(matches!(
        block_on(harness.plane.apply_project(other)),
        Err(WorkError::Conflict(_))
    ));
    first_message(&harness, "hello", None);
    let renamed = Project::new(
        "fogon",
        KeyPrefix::new("ZZ").expect("p"),
        AgentProfile::new("claude-code"),
    );
    assert!(matches!(
        block_on(harness.plane.apply_project(renamed)),
        Err(WorkError::Conflict(_))
    ));
}

#[test]
fn complete_after_a_manual_move_closes_the_run() {
    for moved in [TicketStatus::Done, TicketStatus::Blocked] {
        let harness = Harness::new();
        let key = first_message(&harness, "hello", None).ticket.key;
        let (run, _) = claimed_and_started(&harness);
        block_on(harness.plane.move_ticket(&key, moved)).expect("a human moves it");
        let closed = block_on(
            harness
                .plane
                .complete(&run.id, "rt", Completion::succeeded()),
        )
        .expect("the run closes");
        assert_eq!(closed.status, RunStatus::Succeeded);
        let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
        assert_eq!(ticket.status, moved, "the human's move stands");
    }
}

#[test]
fn a_run_lost_with_a_queued_follow_up_leaves_the_ticket_claimable() {
    let harness = Harness::new();
    let posted = first_message(&harness, "hello", None);
    let key = posted.ticket.key;
    let (run, _) = claimed_and_started(&harness);
    let follow_up = PostMessage {
        project: "fogon".to_owned(),
        ticket: Some(key.clone()),
        text: "and also this".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    let queued = block_on(harness.plane.post_message(follow_up))
        .expect("post")
        .run
        .expect("a follow-up run");
    harness.clock.advance(LEASE_TTL_MS);
    let report = block_on(harness.plane.sweep_leases()).expect("sweep");
    assert_eq!(report.lost, vec![run.id]);
    let ticket = block_on(harness.plane.ticket(&key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Todo);
    let task = block_on(harness.plane.claim_once(&claim("rt2")))
        .expect("the claim does not fail")
        .expect("the follow-up is claimable");
    assert_eq!(task.run.id, queued.id);
}

#[test]
fn a_claim_skips_a_run_whose_ticket_cannot_take_it() {
    let harness = Harness::new();
    let stuck = first_message(&harness, "stuck", None).ticket;
    harness.clock.advance(10);
    let next = first_message(&harness, "next", None);
    // A ticket left `done` by a human while its run still waits: the claim cannot start it.
    let mut broken = stuck.clone();
    broken.status = TicketStatus::Done;
    block_on(harness.store.commit(Changes {
        tickets: vec![broken],
        ..Changes::default()
    }))
    .expect("poison");
    let task = block_on(harness.plane.claim_once(&claim("rt")))
        .expect("one bad run never fails the claim")
        .expect("the next run");
    assert_eq!(task.ticket.key, next.ticket.key);
    assert!(
        block_on(harness.plane.claim_once(&claim("rt2")))
            .expect("claim")
            .is_none()
    );
}

/// What the racing clock does at the reading it fires on.
type Race = std::sync::Arc<dyn Fn(&ControlPlane) + Send + Sync>;

/// A clock that, once armed, lets another writer commit at the n-th reading (or at every
/// reading): the instant between a use case reading a run and writing it back.
struct RacingClock {
    plane: std::sync::OnceLock<ControlPlane>,
    reads: std::sync::atomic::AtomicUsize,
    fire_at: std::sync::atomic::AtomicUsize,
    every: std::sync::atomic::AtomicBool,
    inside: std::sync::atomic::AtomicBool,
    now: std::sync::atomic::AtomicI64,
    race: std::sync::Mutex<Option<Race>>,
}

impl Clock for RacingClock {
    fn now_ms(&self) -> i64 {
        use std::sync::atomic::Ordering::SeqCst;
        if !self.inside.load(SeqCst) {
            let at = self.fire_at.load(SeqCst);
            let read = self.reads.fetch_add(1, SeqCst) + 1;
            if at != 0 && (read == at || (self.every.load(SeqCst) && read >= at)) {
                self.inside.store(true, SeqCst);
                let race = self.race.lock().expect("lock").clone();
                if let (Some(plane), Some(race)) = (self.plane.get(), race) {
                    race(plane);
                }
                self.inside.store(false, SeqCst);
            }
        }
        self.now.load(SeqCst)
    }
}

/// A plane over the racing clock, with the bus to look at, a project and one claimed run held by
/// `rt`. Reads start counting again after the claim.
struct Racing {
    clock: std::sync::Arc<RacingClock>,
    plane: ControlPlane,
    bus: std::sync::Arc<crate::work::testing::RecordingBus>,
    run: RunId,
    ticket: TicketKey,
}

fn heartbeat_race() -> Race {
    std::sync::Arc::new(|plane: &ControlPlane| {
        block_on(plane.heartbeat("rt")).expect("the racing heartbeat");
    })
}

impl Racing {
    fn new() -> Self {
        let clock = std::sync::Arc::new(RacingClock {
            plane: std::sync::OnceLock::new(),
            reads: 0.into(),
            fire_at: 0.into(),
            every: false.into(),
            inside: false.into(),
            now: 1_000_000.into(),
            race: std::sync::Mutex::new(Some(heartbeat_race())),
        });
        let bus = std::sync::Arc::new(crate::work::testing::RecordingBus::default());
        let plane = ControlPlane::new(Ports {
            store: std::sync::Arc::new(crate::work::testing::InMemoryWorkStore::default()),
            clock: clock.clone(),
            ids: std::sync::Arc::new(crate::work::testing::SequentialIds::default()),
            bus: bus.clone(),
            waker: std::sync::Arc::new(crate::work::testing::CountingWaker::default()),
            prompts: std::sync::Arc::new(EmptyPromptSource),
        });
        let _ = clock.plane.set(plane.clone());
        block_on(plane.apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").expect("prefix"),
            AgentProfile::new("claude-code"),
        )))
        .expect("project");
        block_on(plane.post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "go".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        }))
        .expect("post");
        let task = block_on(plane.claim_once(&claim("rt")))
            .expect("claim")
            .expect("task");
        Self {
            clock,
            plane,
            bus,
            run: task.run.id,
            ticket: task.ticket.key,
        }
    }

    /// Fires the race at the `at`-th reading from now (every reading from there when `every`).
    fn arm(&self, at: usize, every: bool) {
        use std::sync::atomic::Ordering::SeqCst;
        self.clock.reads.store(0, SeqCst);
        self.clock.every.store(every, SeqCst);
        self.clock.fire_at.store(at, SeqCst);
    }

    fn disarm(&self) {
        self.clock
            .fire_at
            .store(0, std::sync::atomic::Ordering::SeqCst);
    }

    fn start(&self) {
        block_on(self.plane.start(&self.run, "rt")).expect("start");
    }

    fn published(&self) -> Vec<DomainEvent> {
        self.bus.events()
    }
}

#[test]
fn a_heartbeat_that_commits_between_the_read_and_the_write_of_a_run_does_not_fail_the_use_case() {
    let racing = Racing::new();
    // The heartbeat of the runtime lands after `start` read the run and before it wrote it.
    racing.arm(2, false);
    let started = block_on(racing.plane.start(&racing.run, "rt"));
    racing.disarm();
    assert!(started.is_ok(), "start lost the race: {started:?}");
    assert_eq!(started.expect("started").status, RunStatus::Running);
}

#[test]
fn events_appended_across_a_race_are_stored_once_and_acked_up_to_the_last() {
    let racing = Racing::new();
    racing.start();
    let batch = [
        text_event(&racing.run.to_string(), 1),
        text_event(&racing.run.to_string(), 2),
        text_event(&racing.run.to_string(), 3),
    ];
    // The heartbeat commits between the read of the run and the write of the batch.
    racing.arm(2, false);
    let ack = block_on(racing.plane.append_events(&racing.run, "rt", &batch));
    racing.disarm();
    let ack = ack.expect("the retry stores the batch");
    assert_eq!(ack.acked_seq, 3);
    let stored = block_on(racing.plane.run_events(&racing.run, 0, 100)).expect("events");
    let seqs: Vec<u64> = stored.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 2, 3], "each event once, in order");
}

#[test]
fn a_run_completed_across_a_race_finishes_once_and_moves_its_ticket_once() {
    let racing = Racing::new();
    racing.start();
    let before = racing.published().len();
    racing.arm(2, false);
    let closed = block_on(
        racing
            .plane
            .complete(&racing.run, "rt", Completion::succeeded()),
    );
    racing.disarm();
    assert_eq!(
        closed.expect("the retry closes the run").status,
        RunStatus::Succeeded
    );
    let published = racing.published();
    let finished = published[before..]
        .iter()
        .filter(|e| matches!(e, DomainEvent::RunFinished { .. }))
        .count();
    let moved: Vec<_> = published[before..]
        .iter()
        .filter(|e| matches!(e, DomainEvent::TicketStatusChanged { .. }))
        .collect();
    assert_eq!(finished, 1, "one RunFinished: {published:?}");
    assert_eq!(moved.len(), 1, "one ticket transition: {moved:?}");
    let ticket = block_on(racing.plane.ticket(&racing.ticket)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::InReview);
}

#[test]
fn a_run_the_sweep_lost_during_the_race_cannot_be_completed() {
    let racing = Racing::new();
    racing.start();
    // What lands between the read and the write is the sweep, a minute and more later: the run
    // is `lost`, so the retry must find the lease gone instead of closing it.
    let clock = racing.clock.clone();
    *racing.clock.race.lock().expect("lock") =
        Some(std::sync::Arc::new(move |plane: &ControlPlane| {
            clock
                .now
                .fetch_add(10 * 60_000, std::sync::atomic::Ordering::SeqCst);
            block_on(plane.sweep_leases()).expect("the sweep");
        }));
    let before = racing.published().len();
    racing.arm(2, false);
    let result = block_on(
        racing
            .plane
            .complete(&racing.run, "rt", Completion::succeeded()),
    );
    racing.disarm();
    assert!(
        matches!(result, Err(WorkError::LeaseLost { .. })),
        "{result:?}"
    );
    let run = block_on(racing.plane.run(&racing.run)).expect("run");
    assert_eq!(run.status, RunStatus::Lost);
    let finished = racing.published()[before..]
        .iter()
        .filter(|e| {
            matches!(
                e,
                DomainEvent::RunFinished {
                    status: RunStatus::Succeeded,
                    ..
                }
            )
        })
        .count();
    assert_eq!(finished, 0, "a lost run is never announced as succeeded");
}

#[test]
fn a_store_that_always_conflicts_is_tried_five_times_and_the_error_comes_out() {
    let racing = Racing::new();
    let before = racing.published().len();
    // Two readings per attempt of `start`, and another writer wins every attempt.
    racing.arm(2, true);
    let result = block_on(racing.plane.start(&racing.run, "rt"));
    let reads = racing.clock.reads.load(std::sync::atomic::Ordering::SeqCst);
    racing.disarm();
    assert!(matches!(result, Err(WorkError::Conflict(_))), "{result:?}");
    assert_eq!(reads, 5 * 2, "five attempts, no more");
    assert_eq!(racing.published().len(), before, "nothing was announced");
}
