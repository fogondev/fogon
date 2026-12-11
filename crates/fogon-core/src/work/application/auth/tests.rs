//! The token rules through the public use cases, over the in-memory stores.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::application::{Completion, PostMessage, WorkError};
use crate::work::domain::{ClaimRequest, Origin, RunStatus, TicketStatus};
use crate::work::testing::{AuthHarness, block_on};

fn spec(name: &str) -> RegisterRuntime {
    RegisterRuntime {
        name: name.to_owned(),
        labels: vec!["mac".to_owned()],
        providers: vec!["claude-code".to_owned()],
        launchers: vec!["host".to_owned()],
        capacity: 2,
    }
}

fn registered(h: &AuthHarness, name: &str) -> Registered {
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    block_on(h.auth.register(&reg.secret, &spec(name))).expect("register")
}

#[test]
fn a_secret_is_shown_once_and_only_its_hash_is_stored() {
    let h = AuthHarness::new();
    let issued = block_on(h.auth.issue(TokenKind::User, "app", None)).expect("issue");
    let stored = h.store.tokens();
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0].hash, issued.secret);
    assert!(!format!("{stored:?}{issued:?}").contains(&issued.secret));
    assert_eq!(
        block_on(h.auth.authenticate(&issued.secret)).expect("auth"),
        Principal::User {
            token: issued.record.id
        }
    );
}

#[test]
fn an_unknown_or_revoked_token_is_refused() {
    let h = AuthHarness::new();
    assert_eq!(
        block_on(h.auth.authenticate("made-up")),
        Err(AuthError::Unauthorized)
    );
    let admin = block_on(h.auth.issue(TokenKind::Admin, "root", None)).expect("issue");
    assert!(block_on(h.auth.authenticate(&admin.secret)).is_ok());
    block_on(h.auth.revoke(&admin.record.id)).expect("revoke");
    assert_eq!(
        block_on(h.auth.authenticate(&admin.secret)),
        Err(AuthError::Unauthorized)
    );
    assert!(matches!(
        block_on(h.auth.revoke("ghost")),
        Err(AuthError::Work(WorkError::NotFound { .. }))
    ));
}

#[test]
fn a_registration_token_registers_once_and_expires() {
    let h = AuthHarness::new();
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    let done = block_on(h.auth.register(&reg.secret, &spec("mac"))).expect("register");
    assert_eq!(done.runtime.name, "mac");
    assert_eq!(
        block_on(h.auth.register(&reg.secret, &spec("other"))),
        Err(AuthError::Unauthorized),
        "single use"
    );
    let late = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(1_000))).expect("issue");
    h.clock.advance(1_000);
    assert_eq!(
        block_on(h.auth.register(&late.secret, &spec("late"))),
        Err(AuthError::Unauthorized),
        "expired"
    );
}

#[test]
fn only_a_registration_token_can_register_and_a_bad_request_spends_nothing() {
    let h = AuthHarness::new();
    let user = block_on(h.auth.issue(TokenKind::User, "app", None)).expect("issue");
    assert_eq!(
        block_on(h.auth.register(&user.secret, &spec("mac"))),
        Err(AuthError::Unauthorized)
    );
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    let mut bad = spec("mac");
    bad.capacity = 0;
    assert!(matches!(
        block_on(h.auth.register(&reg.secret, &bad)),
        Err(AuthError::Invalid(_))
    ));
    assert!(block_on(h.auth.register(&reg.secret, &spec("mac"))).is_ok());
}

#[test]
fn a_runtime_name_is_unique_among_registered_runtimes() {
    let h = AuthHarness::new();
    registered(&h, "mac");
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    assert!(matches!(
        block_on(h.auth.register(&reg.secret, &spec("mac"))),
        Err(AuthError::Work(WorkError::Conflict(_)))
    ));
    assert!(
        block_on(h.auth.register(&reg.secret, &spec("other"))).is_ok(),
        "the refused request left the token usable"
    );
}

#[test]
fn a_runtime_token_is_the_runtimes_and_only_reaches_the_runtime_routes() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    let principal = block_on(h.auth.authenticate(&done.token.secret)).expect("auth");
    assert_eq!(
        principal,
        Principal::Runtime {
            token: done.token.record.id.clone(),
            runtime_id: done.runtime.id.clone(),
            name: "mac".to_owned()
        }
    );
    assert_eq!(authorize(&principal, Access::Runtime), Ok(()));
    for access in [Access::User, Access::Admin, Access::Registration] {
        assert_eq!(authorize(&principal, access), Err(AuthError::Forbidden));
    }
    let admin = Principal::Admin { token: "a".into() };
    let user = Principal::User { token: "u".into() };
    assert_eq!(authorize(&admin, Access::User), Ok(()));
    assert_eq!(authorize(&admin, Access::Admin), Ok(()));
    assert_eq!(authorize(&user, Access::Admin), Err(AuthError::Forbidden));
    assert_eq!(authorize(&user, Access::Runtime), Err(AuthError::Forbidden));
    assert_eq!(
        authorize(&admin, Access::Runtime),
        Err(AuthError::Forbidden)
    );
}

#[test]
fn deregistering_revokes_the_token_and_requeues_the_claimed_runs() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    block_on(h.work.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(h.work.plane.claim_once(&ClaimRequest {
        runtime: "mac".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
    }))
    .expect("claim")
    .expect("task");
    block_on(h.auth.deregister(&h.work.plane, &done.runtime.id)).expect("deregister");
    assert_eq!(
        block_on(h.auth.authenticate(&done.token.secret)),
        Err(AuthError::Unauthorized)
    );
    assert!(block_on(h.auth.runtimes()).expect("list").is_empty());
    let run = block_on(h.work.plane.run(&task.run.id)).expect("run");
    assert_eq!(run.status, RunStatus::Queued, "back in the queue");
    assert_eq!(run.attempt, 2);
    assert!(
        block_on(
            h.work
                .plane
                .complete(&run.id, "mac", Completion::succeeded())
        )
        .is_err()
    );
}

#[test]
fn deregistering_a_running_run_loses_it_and_blocks_the_ticket() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    let posted = block_on(h.work.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(h.work.plane.claim_once(&ClaimRequest {
        runtime: "mac".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
    }))
    .expect("claim")
    .expect("task");
    block_on(h.work.plane.start(&task.run.id, "mac")).expect("start");
    block_on(h.auth.deregister(&h.work.plane, &done.runtime.id)).expect("deregister");
    let run = block_on(h.work.plane.run(&task.run.id)).expect("run");
    assert_eq!(run.status, RunStatus::Lost);
    let ticket = block_on(h.work.plane.ticket(&posted.ticket.key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Blocked);
}

#[test]
fn the_registry_says_who_is_online() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    assert!(block_on(h.auth.runtimes()).expect("list")[0].online);
    h.clock.advance(ONLINE_WINDOW_MS + 1);
    assert!(!block_on(h.auth.runtimes()).expect("list")[0].online);
    block_on(h.auth.seen(&done.runtime.id)).expect("seen");
    assert!(block_on(h.auth.runtimes()).expect("list")[0].online);
}

#[test]
fn the_registration_request_is_validated() {
    let mut ok = spec("mac-mini.1");
    assert!(ok.validate().is_ok());
    for change in [
        |s: &mut RegisterRuntime| s.name = String::new(),
        |s: &mut RegisterRuntime| s.name = "has space".to_owned(),
        |s: &mut RegisterRuntime| s.providers.clear(),
        |s: &mut RegisterRuntime| s.capacity = 65,
        |s: &mut RegisterRuntime| s.labels = vec![String::new()],
    ] {
        change(&mut ok);
        assert!(matches!(ok.validate(), Err(AuthError::Invalid(_))));
        ok = spec("mac-mini.1");
    }
}
