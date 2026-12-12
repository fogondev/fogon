//! Unit tests of the work domain: every rule of the design tables, including the forbidden moves.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;

const NOW: i64 = 1_000_000;

fn key(text: &str) -> TicketKey {
    text.parse().expect("key")
}

fn ticket(status: TicketStatus) -> Ticket {
    let mut ticket = Ticket::open(
        TicketId::new("t1"),
        "fogon".to_owned(),
        key("FOGO-1"),
        TicketDraft {
            title: "hello".to_owned(),
            description: String::new(),
            origin: Origin::Chat,
            status: TicketStatus::Backlog,
        },
        NOW,
    );
    ticket.status = status;
    ticket
}

fn queued(id: &str, ticket: &str, project: &str, at: i64) -> Run {
    Run::enqueue(
        RunId::new(id),
        TicketId::new(ticket),
        project,
        &AgentProfile::new("claude-code"),
        at,
    )
}

fn request(runtime: &str) -> ClaimRequest {
    ClaimRequest {
        runtime: runtime.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }
}

fn grant(runtime: &str) -> ClaimGrant {
    ClaimGrant {
        runtime: runtime.to_owned(),
        messages_to: 0,
        session_in: None,
    }
}

fn outcome(status: RunStatus) -> Outcome {
    Outcome {
        status,
        usage: RunUsage::default(),
        session: None,
        failure: None,
    }
}

fn stamp(messages_to: u32) -> ClaimStamp {
    ClaimStamp {
        now: NOW,
        ttl_ms: LEASE_TTL_MS,
        messages_to,
    }
}

fn running(attempt: u32) -> Run {
    let mut run = queued("r1", "t1", "fogon", NOW);
    run.attempt = attempt;
    run.claim(grant("rt"), NOW, LEASE_TTL_MS).expect("claim");
    run.start(NOW).expect("start");
    run
}

// ---- keys

#[test]
fn a_key_is_prefix_dash_number() {
    let key = key("FOGO-12");
    assert_eq!(key.prefix().as_str(), "FOGO");
    assert_eq!(key.number(), 12);
    assert_eq!(key.to_string(), "FOGO-12");
}

#[test]
fn a_prefix_is_two_to_six_uppercase_letters_or_digits() {
    for good in ["AB", "FOGO", "A1B2C3"] {
        assert!(KeyPrefix::new(good).is_ok(), "{good}");
    }
    for bad in ["", "A", "ABCDEFG", "fogo", "AB-CD", "XY Z", "ÁBC"] {
        assert!(KeyPrefix::new(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_key_needs_a_positive_number_and_no_noise() {
    for bad in [
        "FOGO", "FOGO-0", "FOGO-x", "-1", "fogo-1", "FOGO-1-2", "FOGO--1", " FOGO-1",
    ] {
        assert!(bad.parse::<TicketKey>().is_err(), "{bad}");
    }
}

#[test]
fn the_default_prefix_comes_from_the_name() {
    assert_eq!(
        KeyPrefix::from_name("fogon.dev").expect("p").as_str(),
        "FOGO"
    );
    assert_eq!(KeyPrefix::from_name("ab").expect("p").as_str(), "AB");
    assert!(KeyPrefix::from_name("-").is_err());
}

// ---- ticket machine

const TICKET_MOVES: &[(TicketStatus, TicketStatus)] = &[
    (TicketStatus::Backlog, TicketStatus::Todo),
    (TicketStatus::Todo, TicketStatus::InProgress),
    (TicketStatus::InProgress, TicketStatus::InReview),
    (TicketStatus::InProgress, TicketStatus::Done),
    (TicketStatus::InProgress, TicketStatus::Blocked),
    (TicketStatus::InReview, TicketStatus::Todo),
    (TicketStatus::Blocked, TicketStatus::Todo),
    (TicketStatus::Done, TicketStatus::Todo),
    (TicketStatus::InReview, TicketStatus::Done),
    (TicketStatus::Backlog, TicketStatus::Cancelled),
    (TicketStatus::Todo, TicketStatus::Cancelled),
    (TicketStatus::InProgress, TicketStatus::Cancelled),
    (TicketStatus::InReview, TicketStatus::Cancelled),
    (TicketStatus::Blocked, TicketStatus::Cancelled),
];

#[test]
fn the_ticket_machine_is_exactly_the_design_table() {
    for from in TicketStatus::ALL {
        for to in TicketStatus::ALL {
            let declared = TICKET_MOVES.contains(&(from, to));
            let mut ticket = ticket(from);
            let moved = ticket.transition(to, NOW + 5);
            assert_eq!(moved.is_ok(), declared, "{from:?} -> {to:?}");
            if declared {
                assert_eq!((ticket.status, ticket.updated_at), (to, NOW + 5));
            } else {
                assert_eq!(
                    moved,
                    Err(DomainError::TicketTransition { from, to }),
                    "{from:?} -> {to:?}"
                );
                assert_eq!(ticket.status, from, "a refused move changes nothing");
            }
        }
    }
}

#[test]
fn cancelled_is_final_and_done_returns_only_to_todo() {
    for to in TicketStatus::ALL {
        assert!(!TicketStatus::Cancelled.can_become(to));
    }
    let from_done: Vec<_> = TicketStatus::ALL
        .into_iter()
        .filter(|to| TicketStatus::Done.can_become(*to))
        .collect();
    assert_eq!(from_done, vec![TicketStatus::Todo]);
}

#[test]
fn a_status_round_trips_through_its_name() {
    for status in TicketStatus::ALL {
        assert_eq!(status.as_str().parse::<TicketStatus>(), Ok(status));
    }
    assert!("open".parse::<TicketStatus>().is_err());
}

#[test]
fn the_title_is_the_first_line_of_the_message() {
    assert_eq!(title_from("  Fix the login\nand more"), "Fix the login");
    assert_eq!(title_from("\n\nsecond"), "second");
    assert_eq!(
        title_from(&"x".repeat(300)).chars().count(),
        MAX_TITLE_CHARS
    );
}

// ---- messages

#[test]
fn a_message_needs_text_within_the_cap() {
    let make = |text: &str| {
        NewMessage::new(
            MessageId::new("m"),
            TicketId::new("t"),
            Author::Human,
            text,
            NOW,
        )
    };
    assert!(make("hi").is_ok());
    assert_eq!(make("  \n").unwrap_err(), DomainError::EmptyMessage);
    assert_eq!(
        make(&"x".repeat(MAX_MESSAGE_BYTES + 1)).unwrap_err(),
        DomainError::MessageTooLong
    );
    assert!(make(&"x".repeat(MAX_MESSAGE_BYTES)).is_ok());
}

// ---- run machine

const RUN_MOVES: &[(RunStatus, RunStatus)] = &[
    (RunStatus::Queued, RunStatus::Claimed),
    (RunStatus::Queued, RunStatus::Cancelled),
    (RunStatus::Claimed, RunStatus::Running),
    (RunStatus::Claimed, RunStatus::Queued),
    (RunStatus::Claimed, RunStatus::Failed),
    (RunStatus::Claimed, RunStatus::Cancelled),
    (RunStatus::Running, RunStatus::Succeeded),
    (RunStatus::Running, RunStatus::Failed),
    (RunStatus::Running, RunStatus::Cancelled),
    (RunStatus::Running, RunStatus::Lost),
];

#[test]
fn the_run_machine_is_exactly_the_design_table() {
    for from in RunStatus::ALL {
        for to in RunStatus::ALL {
            assert_eq!(
                from.can_become(to),
                RUN_MOVES.contains(&(from, to)),
                "{from:?} -> {to:?}"
            );
        }
    }
    for status in [
        RunStatus::Succeeded,
        RunStatus::Failed,
        RunStatus::Cancelled,
        RunStatus::Lost,
    ] {
        assert!(status.is_final());
    }
}

#[test]
fn claim_start_and_finish_walk_the_happy_path() {
    let mut run = queued("r1", "t1", "fogon", NOW);
    run.claim(
        ClaimGrant {
            runtime: "rt".to_owned(),
            messages_to: 3,
            session_in: Some("sess".to_owned()),
        },
        NOW + 1,
        LEASE_TTL_MS,
    )
    .expect("claim");
    assert_eq!(run.status, RunStatus::Claimed);
    assert_eq!(run.runtime.as_deref(), Some("rt"));
    let lease = run.lease.clone().expect("lease");
    assert_eq!(
        (lease.runtime.as_str(), lease.expires_at),
        ("rt", NOW + 1 + LEASE_TTL_MS)
    );
    assert_eq!(
        (run.messages_to, run.session_in.as_deref()),
        (3, Some("sess"))
    );
    run.start(NOW + 2).expect("start");
    assert_eq!(
        (run.status, run.started_at),
        (RunStatus::Running, Some(NOW + 2))
    );
    let usage = RunUsage {
        input_tokens: 1,
        output_tokens: 2,
        cache_read_tokens: 3,
        cache_creation_tokens: 4,
    };
    let done = Outcome {
        status: RunStatus::Succeeded,
        usage,
        session: Some("s2".to_owned()),
        failure: None,
    };
    run.finish(done, NOW + 9).expect("finish");
    assert_eq!(
        (run.status, run.finished_at, run.usage),
        (RunStatus::Succeeded, Some(NOW + 9), usage)
    );
    assert_eq!(run.session_out.as_deref(), Some("s2"));
    assert!(run.lease.is_none(), "a finished run holds no lease");
}

#[test]
fn a_finished_run_accepts_no_further_move() {
    let mut run = running(1);
    run.finish(outcome(RunStatus::Succeeded), NOW)
        .expect("finish");
    assert!(run.start(NOW).is_err());
    assert!(run.finish(outcome(RunStatus::Failed), NOW).is_err());
    assert!(run.cancel(NOW).is_err());
}

#[test]
fn finish_takes_only_the_outcomes_a_runtime_may_report() {
    let mut run = running(1);
    assert!(run.finish(outcome(RunStatus::Lost), NOW).is_err());
    assert!(run.finish(outcome(RunStatus::Running), NOW).is_err());
}

#[test]
fn a_heartbeat_renews_the_lease_of_its_owner() {
    let mut run = running(1);
    run.renew(NOW + 15_000, LEASE_TTL_MS).expect("renew");
    let lease = run.lease.expect("lease");
    assert_eq!(lease.last_heartbeat, NOW + 15_000);
    assert_eq!(lease.expires_at, NOW + 15_000 + LEASE_TTL_MS);
}

#[test]
fn only_the_live_owner_holds_the_run() {
    let run = running(1);
    assert!(run.holds("rt", NOW + LEASE_TTL_MS - 1));
    assert!(
        !run.holds("rt", NOW + LEASE_TTL_MS),
        "an expired lease holds nothing"
    );
    assert!(!run.holds("other", NOW));
    assert!(!queued("r2", "t2", "p", NOW).holds("rt", NOW));
}

// ---- cancellation

#[test]
fn cancelling_a_queued_or_claimed_run_is_immediate() {
    let mut run = queued("r1", "t1", "fogon", NOW);
    assert_eq!(run.cancel(NOW + 1), Ok(CancelEffect::Cancelled));
    assert_eq!(
        (run.status, run.finished_at),
        (RunStatus::Cancelled, Some(NOW + 1))
    );
    let mut claimed = queued("r2", "t1", "fogon", NOW);
    claimed
        .claim(grant("rt"), NOW, LEASE_TTL_MS)
        .expect("claim");
    assert_eq!(claimed.cancel(NOW + 1), Ok(CancelEffect::Cancelled));
    assert!(claimed.lease.is_none());
}

#[test]
fn cancelling_a_running_run_only_asks_the_runtime() {
    let mut run = running(1);
    assert_eq!(run.cancel(NOW + 1), Ok(CancelEffect::Requested));
    assert_eq!(run.status, RunStatus::Running);
    assert!(run.cancel_requested);
    assert_eq!(
        run.cancel(NOW + 2),
        Ok(CancelEffect::Requested),
        "asking twice is harmless"
    );
}

// ---- claim policy

fn context(max: &[(&str, u32)], active: &[Run]) -> ClaimContext {
    ClaimContext::new(
        max.iter().map(|(p, n)| ((*p).to_owned(), *n)).collect(),
        active,
    )
}

fn active_run(id: &str, ticket: &str, project: &str) -> Run {
    let mut run = queued(id, ticket, project, NOW);
    run.claim(grant("rt"), NOW, LEASE_TTL_MS).expect("claim");
    run
}

#[test]
fn the_oldest_eligible_run_is_picked() {
    let runs = vec![
        queued("r2", "t2", "p", 20),
        queued("r1", "t1", "p", 10),
        queued("r3", "t3", "p", 30),
    ];
    let picked = plan(&request("rt"), &runs, &context(&[("p", 9)], &[]));
    assert_eq!(picked, Some(RunId::new("r1")));
}

#[test]
fn equal_ages_break_by_id_so_the_pick_is_deterministic() {
    let runs = vec![queued("rb", "t2", "p", 10), queued("ra", "t1", "p", 10)];
    assert_eq!(
        plan(&request("rt"), &runs, &context(&[("p", 9)], &[])),
        Some(RunId::new("ra"))
    );
}

#[test]
fn no_free_slots_or_no_runs_claim_nothing() {
    let runs = vec![queued("r1", "t1", "p", 10)];
    let mut none = request("rt");
    none.free_slots = 0;
    assert_eq!(plan(&none, &runs, &context(&[("p", 1)], &[])), None);
    assert_eq!(plan(&request("rt"), &[], &context(&[], &[])), None);
}

#[test]
fn the_provider_must_be_supported() {
    let runs = vec![queued("r1", "t1", "p", 10)];
    let mut other = request("rt");
    other.providers = vec!["codex".to_owned()];
    assert_eq!(plan(&other, &runs, &context(&[("p", 1)], &[])), None);
}

#[test]
fn a_run_naming_a_runtime_goes_only_to_it() {
    let mut run = queued("r1", "t1", "p", 10);
    run.requirements.runtime = Some("mac".to_owned());
    let ctx = context(&[("p", 1)], &[]);
    assert_eq!(
        plan(&request("mac"), std::slice::from_ref(&run), &ctx),
        Some(RunId::new("r1"))
    );
    assert_eq!(plan(&request("vps"), &[run], &ctx), None);
}

#[test]
fn a_run_naming_a_label_goes_to_a_runtime_that_has_it() {
    let mut run = queued("r1", "t1", "p", 10);
    run.requirements.label = Some("gpu".to_owned());
    let ctx = context(&[("p", 1)], &[]);
    let mut with = request("rt");
    with.labels = vec!["gpu".to_owned()];
    assert_eq!(
        plan(&with, std::slice::from_ref(&run), &ctx),
        Some(RunId::new("r1"))
    );
    assert_eq!(plan(&request("rt"), &[run], &ctx), None);
}

#[test]
fn a_project_runs_at_most_its_limit_and_the_default_is_one() {
    assert_eq!(DEFAULT_MAX_CONCURRENT_RUNS, 1);
    let runs = vec![queued("r2", "t2", "p", 20)];
    let busy = [active_run("r1", "t1", "p")];
    assert_eq!(
        plan(&request("rt"), &runs, &context(&[("p", 1)], &busy)),
        None
    );
    assert_eq!(
        plan(&request("rt"), &runs, &context(&[("p", 2)], &busy)),
        Some(RunId::new("r2"))
    );
}

#[test]
fn a_project_at_its_limit_does_not_block_another_project() {
    let runs = vec![
        queued("r1", "t1", "full", 10),
        queued("r2", "t2", "free", 20),
    ];
    let busy = [active_run("a1", "ta", "full")];
    let picked = plan(
        &request("rt"),
        &runs,
        &context(&[("full", 1), ("free", 1)], &busy),
    );
    assert_eq!(picked, Some(RunId::new("r2")));
}

#[test]
fn two_runs_of_one_ticket_never_run_at_once() {
    let runs = vec![queued("r2", "t1", "p", 20)];
    let busy = [active_run("r1", "t1", "p")];
    assert_eq!(
        plan(&request("rt"), &runs, &context(&[("p", 5)], &busy)),
        None
    );
}

#[test]
fn a_project_without_a_declared_limit_uses_the_default() {
    let runs = vec![queued("r2", "t2", "p", 20)];
    let busy = [active_run("r1", "t1", "p")];
    assert_eq!(plan(&request("rt"), &runs, &context(&[], &busy)), None);
    assert_eq!(
        plan(&request("rt"), &runs, &context(&[], &[])),
        Some(RunId::new("r2"))
    );
}

#[test]
fn applying_a_claim_moves_run_and_ticket() {
    let mut ticket = ticket(TicketStatus::Todo);
    ticket.session = Some(TicketSession {
        id: "s".to_owned(),
        runtime: "rt".to_owned(),
    });
    let (run, ticket) = apply_claim(
        queued("r1", "t1", "p", 10),
        ticket,
        &request("rt"),
        stamp(4),
    )
    .expect("claim");
    assert_eq!(
        (run.status, ticket.status),
        (RunStatus::Claimed, TicketStatus::InProgress)
    );
    assert_eq!((run.messages_to, run.session_in.as_deref()), (4, Some("s")));
}

#[test]
fn a_session_resumes_only_on_the_runtime_that_holds_it() {
    let mut ticket = ticket(TicketStatus::Todo);
    ticket.session = Some(TicketSession {
        id: "s".to_owned(),
        runtime: "mac".to_owned(),
    });
    let (run, _) = apply_claim(
        queued("r1", "t1", "p", 10),
        ticket,
        &request("vps"),
        stamp(0),
    )
    .expect("claim");
    assert_eq!(run.session_in, None);
}

#[test]
fn applying_a_claim_to_a_ticket_that_is_not_todo_is_a_domain_error() {
    let result = apply_claim(
        queued("r1", "t1", "p", 10),
        ticket(TicketStatus::Done),
        &request("rt"),
        stamp(0),
    );
    assert!(matches!(result, Err(DomainError::TicketTransition { .. })));
}

// ---- lease expiry

#[test]
fn a_live_lease_never_expires() {
    assert_eq!(expiry(&running(1), NOW + LEASE_TTL_MS - 1), None);
    assert_eq!(
        expiry(&queued("r", "t", "p", NOW), NOW + 10 * LEASE_TTL_MS),
        None
    );
}

#[test]
fn an_expired_claimed_run_goes_back_to_the_queue_with_one_more_attempt() {
    let mut run = queued("r1", "t1", "p", NOW);
    run.claim(grant("rt"), NOW, LEASE_TTL_MS).expect("claim");
    assert_eq!(expiry(&run, NOW + LEASE_TTL_MS), Some(Expiry::Requeue));
    run.requeue().expect("requeue");
    assert_eq!((run.status, run.attempt), (RunStatus::Queued, 2));
    assert!(run.lease.is_none() && run.runtime.is_none());
    assert_eq!(run.queued_at, NOW, "it keeps its place in the queue");
}

#[test]
fn the_third_expiry_of_a_claimed_run_fails_it() {
    let mut run = queued("r1", "t1", "p", NOW);
    run.attempt = MAX_ATTEMPTS;
    run.claim(grant("rt"), NOW, LEASE_TTL_MS).expect("claim");
    assert_eq!(expiry(&run, NOW + LEASE_TTL_MS), Some(Expiry::Exhausted));
    run.exhaust(NOW + LEASE_TTL_MS).expect("exhaust");
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(
        run.failure.as_ref().map(|f| f.code.as_str()),
        Some("attempts_exhausted")
    );
}

#[test]
fn an_expired_running_run_is_lost_and_is_not_retried_by_default() {
    let mut run = running(1);
    assert_eq!(
        expiry(&run, NOW + LEASE_TTL_MS),
        Some(Expiry::Lost { retry: false })
    );
    run.lose(NOW + LEASE_TTL_MS).expect("lose");
    assert_eq!(
        (run.status, run.finished_at),
        (RunStatus::Lost, Some(NOW + LEASE_TTL_MS))
    );
    assert_eq!(
        run.failure.as_ref().map(|f| f.code.as_str()),
        Some("runtime_lost")
    );
}

#[test]
fn retry_lost_asks_for_a_retry_until_the_attempts_run_out() {
    let mut first = running(1);
    first.retry_lost = true;
    assert_eq!(
        expiry(&first, NOW + LEASE_TTL_MS),
        Some(Expiry::Lost { retry: true })
    );
    let mut last = running(MAX_ATTEMPTS);
    last.retry_lost = true;
    assert_eq!(
        expiry(&last, NOW + LEASE_TTL_MS),
        Some(Expiry::Lost { retry: false })
    );
}

#[test]
fn a_retry_of_a_lost_run_is_a_new_queued_run_with_the_next_attempt() {
    let mut lost = running(1);
    lost.retry_lost = true;
    lost.session_out = Some("s".to_owned());
    let next = lost.retry(RunId::new("r2"), NOW + 7);
    assert_eq!(
        (next.status, next.attempt, next.queued_at),
        (RunStatus::Queued, 2, NOW + 7)
    );
    assert_eq!((next.ticket.as_str(), next.retry_lost), ("t1", true));
}

// ---- watchdog

#[test]
fn the_watchdog_cuts_at_150_percent_of_the_minutes_plus_a_minute() {
    let mut run = running(1);
    run.max_minutes = 10;
    assert_eq!(run.watchdog_deadline(), Some(NOW + 15 * 60_000 + 60_000));
    assert!(!run.past_watchdog(NOW + 16 * 60_000));
    assert!(run.past_watchdog(NOW + 16 * 60_000 + 1));
    run.cancel_requested = true;
    assert!(
        !run.past_watchdog(NOW + 99 * 60_000),
        "already asked to stop"
    );
    assert_eq!(queued("r", "t", "p", NOW).watchdog_deadline(), None);
}

// ---- event order

fn event(seq: u64) -> RunEvent {
    RunEvent::new(RunId::new("r1"), seq, NOW, EventKind::Text, "hello")
}

#[test]
fn the_next_events_are_accepted_in_order() {
    let accepted = accept_events(0, &[event(1), event(2), event(3)]).expect("accept");
    assert_eq!(accepted.acked_seq, 3);
    assert_eq!(accepted.fresh.len(), 3);
}

#[test]
fn what_was_already_stored_is_ignored() {
    let accepted = accept_events(2, &[event(1), event(2), event(3)]).expect("accept");
    assert_eq!(
        accepted.fresh.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![3]
    );
    assert_eq!(accepted.acked_seq, 3);
    let replay = accept_events(3, &[event(2), event(3)]).expect("replay");
    assert!(replay.fresh.is_empty());
    assert_eq!(replay.acked_seq, 3);
}

#[test]
fn a_gap_is_an_error_that_names_the_expected_seq() {
    assert_eq!(
        accept_events(2, &[event(5)]).unwrap_err(),
        DomainError::SeqGap { expected_seq: 3 }
    );
    assert_eq!(
        accept_events(0, &[event(2)]).unwrap_err(),
        DomainError::SeqGap { expected_seq: 1 }
    );
    assert_eq!(
        accept_events(0, &[event(1), event(3)]).unwrap_err(),
        DomainError::SeqGap { expected_seq: 2 }
    );
}

#[test]
fn an_empty_batch_acks_what_is_stored() {
    let accepted = accept_events(4, &[]).expect("accept");
    assert_eq!((accepted.acked_seq, accepted.fresh.len()), (4, 0));
}

#[test]
fn a_batch_has_at_most_256_events() {
    let batch: Vec<_> = (1..=257).map(event).collect();
    assert_eq!(
        accept_events(0, &batch).unwrap_err(),
        DomainError::BatchTooLarge
    );
    assert!(accept_events(0, &batch[..256]).is_ok());
}

#[test]
fn an_event_is_cut_at_16_kib_and_marked() {
    let big = RunEvent::new(
        RunId::new("r"),
        1,
        NOW,
        EventKind::ToolResult,
        &"é".repeat(MAX_EVENT_BYTES),
    );
    assert!(big.truncated);
    assert!(big.payload.len() <= MAX_EVENT_BYTES);
    assert!(big.payload.is_char_boundary(big.payload.len()));
    let small = event(1);
    assert!(!small.truncated);
}

#[test]
fn the_orchestrator_rejects_an_event_over_the_cap_the_runtime_should_have_cut() {
    let mut oversized = event(1);
    oversized.payload = "x".repeat(MAX_EVENT_BYTES + 1);
    assert_eq!(
        accept_events(0, &[oversized]).unwrap_err(),
        DomainError::EventTooLarge
    );
}

#[test]
fn event_kinds_round_trip_through_their_names() {
    for kind in EventKind::ALL {
        assert_eq!(kind.as_str().parse::<EventKind>(), Ok(kind));
    }
    assert_eq!(EventKind::ALL.len(), 9);
}

// ---- project

#[test]
fn a_project_defaults_to_one_concurrent_run() {
    let project = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("p"),
        AgentProfile::new("claude-code"),
    );
    assert_eq!(project.max_concurrent_runs, 1);
    assert_eq!(project.profile.max_minutes(), 240);
}

#[test]
fn a_run_takes_its_requirements_from_the_profile() {
    let mut profile = AgentProfile::new("claude-code");
    profile.runtime = Some("mac".to_owned());
    profile.limits_minutes = Some(30);
    assert_eq!(profile.requirements().runtime.as_deref(), Some("mac"));
    assert_eq!(profile.max_minutes(), 30);
}

#[test]
fn a_workspace_name_is_lowercase_letters_digits_and_dashes_from_a_letter() {
    for good in ["default", "a", "team-1", "a1-b2-c3", &"a".repeat(32)] {
        assert_eq!(WorkspaceName::new(good).expect(good).as_str(), good);
    }
    for bad in [
        "",
        "1team",
        "-team",
        "Team",
        "team_a",
        "team a",
        "équipo",
        &"a".repeat(33),
    ] {
        assert!(
            matches!(WorkspaceName::new(bad), Err(DomainError::Invalid(_))),
            "{bad}"
        );
    }
    let message = WorkspaceName::new("Bad").unwrap_err().to_string();
    assert!(message.contains("\"Bad\""), "{message}");
}

#[test]
fn the_default_workspace_is_named_default() {
    assert_eq!(DEFAULT_WORKSPACE, "default");
    assert_eq!(WorkspaceName::default().as_str(), "default");
    assert_eq!(WorkspaceName::default().to_string(), "default");
    assert_eq!(
        WorkspaceName::new(DEFAULT_WORKSPACE).expect("valid"),
        WorkspaceName::default()
    );
}

#[test]
fn a_new_project_lands_in_the_default_workspace_and_can_move() {
    let project = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    assert_eq!(project.workspace, WorkspaceName::default());
    let team = WorkspaceName::new("team").expect("name");
    let moved = project.clone().in_workspace(team.clone());
    assert_eq!(moved.workspace, team);
    assert_eq!(
        (moved.name.as_str(), moved.key_prefix.as_str()),
        ("fogon", "FOGO")
    );
}

#[test]
fn an_agent_name_follows_the_workspace_name_rule() {
    for good in ["developer", "a", "dev-2", &"a".repeat(32)] {
        assert_eq!(AgentName::new(good).expect(good).as_str(), good);
    }
    for bad in ["", "2dev", "-dev", "Dev", "dev_a", "dev a", &"a".repeat(33)] {
        assert!(
            matches!(AgentName::new(bad), Err(DomainError::Invalid(_))),
            "{bad}"
        );
    }
    let message = AgentName::new("Bad").unwrap_err().to_string();
    assert!(
        message.contains("agent name") && message.contains("\"Bad\""),
        "{message}"
    );
}

#[test]
fn the_agent_of_a_project_is_named_after_it_and_always_valid() {
    let none = |_: &str| false;
    for (project, expected) in [
        ("fogon", "fogon-agent"),
        ("My_Project.v2", "my-project-v2-agent"),
        ("1st", "p-1st-agent"),
        ("", "p--agent"),
        ("ñandú", "p--and--agent"),
        (&"a".repeat(40), &format!("{}-agent", "a".repeat(26))),
    ] {
        let name = AgentName::derived_from(project, none);
        assert_eq!(name.as_str(), expected, "{project}");
        assert!(AgentName::new(name.as_str()).is_ok(), "{project}");
    }
    // A taken name moves to the next free counter, still within 32 characters.
    let taken = |name: &str| name == "fogon-agent" || name == "fogon-agent-2";
    assert_eq!(
        AgentName::derived_from("fogon", taken).as_str(),
        "fogon-agent-3"
    );
    let long = "a".repeat(40);
    let first = format!("{}-agent", "a".repeat(26));
    let next = AgentName::derived_from(&long, |name| name == first);
    assert_eq!(next.as_str(), format!("{}-agent-2", "a".repeat(24)));
}

#[test]
fn a_new_agent_has_no_template_and_a_new_project_no_default_agent() {
    let agent = Agent::new(
        WorkspaceName::default(),
        AgentName::new("dev").expect("name"),
        AgentProfile::new("claude-code"),
        NOW,
    );
    assert_eq!(agent.template, None);
    assert!(agent.instructions.is_empty() && agent.skills.is_empty());
    assert_eq!((agent.created_at, agent.updated_at), (NOW, NOW));
    assert_eq!(agent.max_parallel_runs, None);
    assert!(!agent.talk.enabled);
    let project = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    assert_eq!(project.default_agent, None);
}

#[test]
fn a_sandbox_image_is_optional_and_must_be_one_token_of_bounded_length() {
    let mut agent = Agent::new(
        WorkspaceName::default(),
        AgentName::new("dev").expect("name"),
        AgentProfile::new("claude-code"),
        NOW,
    );
    assert_eq!(agent.sandbox_image, None, "absent: the machine's image");
    agent.validate().expect("no image is valid");
    for good in [
        "fogon-sandbox:dev",
        "registry.local:5000/team/img@sha256:abc",
    ] {
        agent.sandbox_image = Some(good.to_owned());
        agent.validate().expect(good);
    }
    for bad in [
        "",
        " ",
        "two words",
        " lead",
        "tab\there",
        "new\nline",
        "nul\0",
        "--rm",
        "-t",
    ] {
        agent.sandbox_image = Some(bad.to_owned());
        let error = agent.validate().expect_err(bad).to_string();
        assert!(error.contains("sandbox.image"), "{error}");
    }
    agent.sandbox_image = Some("a".repeat(257));
    assert!(agent.validate().is_err(), "too long");
    agent.sandbox_image = Some("a".repeat(256));
    agent.validate().expect("at the bound");
}

#[test]
fn a_harness_is_optional_and_lean_or_guided() {
    let mut agent = Agent::new(
        WorkspaceName::default(),
        AgentName::new("dev").expect("name"),
        AgentProfile::new("claude-code"),
        NOW,
    );
    assert_eq!(agent.harness, None, "absent: the profile's, else lean");
    agent.validate().expect("no harness is valid");
    for good in ["lean", "guided"] {
        agent.harness = Some(good.to_owned());
        agent.validate().expect(good);
    }
    for bad in ["", "Lean", "heavy", " guided"] {
        agent.harness = Some(bad.to_owned());
        let error = agent.validate().expect_err(bad).to_string();
        assert!(error.contains("harness"), "{error}");
    }
}

#[test]
fn can_create_defaults_by_level_and_reads_back_by_name() {
    // D160: an agent of a whole workspace (assigned to no project) creates in its workspace and
    // its projects; an agent of projects creates nothing, until its can_create says otherwise.
    assert_eq!(CanCreate::default_for(0), CanCreate::Workspace);
    assert_eq!(CanCreate::default_for(1), CanCreate::None);
    assert_eq!(CanCreate::default_for(3), CanCreate::None);
    for (text, value) in [
        ("none", CanCreate::None),
        ("projects", CanCreate::Projects),
        ("workspace", CanCreate::Workspace),
    ] {
        assert_eq!(CanCreate::parse(text).expect(text), value);
        assert_eq!(value.as_str(), text);
    }
    for bad in ["", "all", "Workspace", " none"] {
        let error = CanCreate::parse(bad).expect_err(bad).to_string();
        assert!(error.contains("can_create"), "{error}");
    }
    let mut agent = Agent::new(
        WorkspaceName::default(),
        AgentName::new("dev").expect("name"),
        AgentProfile::new("claude-code"),
        NOW,
    );
    assert_eq!(agent.can_create, None, "absent: the default of its level");
    assert_eq!(agent.creates(0), CanCreate::Workspace);
    assert_eq!(agent.creates(2), CanCreate::None);
    agent.can_create = Some(CanCreate::Projects);
    assert_eq!(agent.creates(0), CanCreate::Projects);
    assert_eq!(agent.creates(2), CanCreate::Projects);
}

#[test]
fn a_ticket_made_by_an_agent_has_the_agent_origin_and_a_chain_depth() {
    assert_eq!(Origin::Agent.as_str(), "agent");
    assert_eq!(Origin::parse("agent").expect("origin"), Origin::Agent);
    let human = ticket(TicketStatus::Todo);
    assert_eq!(human.creation, None);
    assert_eq!(human.chain_depth(), 0);
    let mut made = ticket(TicketStatus::Todo);
    made.creation = Some(Creation {
        agent: AgentName::new("architect").expect("name"),
        run: RunId::new("r1"),
        depth: 2,
    });
    assert_eq!(made.chain_depth(), 2);
}
