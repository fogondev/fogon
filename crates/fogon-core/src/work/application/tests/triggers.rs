//! Triggers through the use cases (S13, D159, T8.1): an event that a trigger reacts to makes one
//! ticket for its agent with a run queued, a redelivery makes nothing, an event it does not list is
//! ignored, and the agent's maximum of parallel runs holds for triggered runs.

use std::sync::Arc;

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

fn agent_name(text: &str) -> AgentName {
    AgentName::new(text).expect("agent name")
}

fn trigger_name(text: &str) -> TriggerName {
    TriggerName::new(text).expect("trigger name")
}

/// A harness with agent `dev` assigned to `fogon`; `cap` is its maximum of parallel runs.
fn harness(cap: Option<u32>) -> (Harness, TriggerService) {
    let harness = Harness::new();
    let mut project = block_on(harness.plane.project_in(&default(), "fogon")).expect("project");
    project.max_concurrent_runs = 5;
    block_on(harness.plane.apply_project(project)).expect("project");
    block_on(harness.plane.create_agent(
        &default(),
        agent_name("dev"),
        None,
        AgentOverrides {
            max_parallel_runs: cap,
            ..AgentOverrides::default()
        },
    ))
    .expect("agent");
    block_on(
        harness
            .plane
            .assign_agent(&default(), "fogon", &agent_name("dev")),
    )
    .expect("assign");
    let service = TriggerService::new(
        harness.store.clone(),
        harness.plane.clone(),
        harness.clock.clone(),
    );
    (harness, service)
}

fn issues_trigger(service: &TriggerService, agent: &str) -> Trigger {
    Trigger::new(
        default(),
        trigger_name("issues"),
        TriggerSource::Github,
        agent_name(agent),
        "fogon",
        &["acme/web".to_owned()],
        &["issues.opened".to_owned()],
        "",
        "",
        service.now_ms(),
    )
    .expect("trigger")
}

fn event(delivery: &str, action: &str) -> TriggerEvent {
    TriggerEvent {
        delivery: delivery.to_owned(),
        kind: "issues".to_owned(),
        action: Some(action.to_owned()),
        repo: "acme/web".to_owned(),
        title: "It breaks".to_owned(),
        url: "https://github.com/acme/web/issues/7".to_owned(),
        number: Some(7),
        sender: "ana".to_owned(),
        text: "steps to reproduce".to_owned(),
    }
}

fn applied(service: &TriggerService, agent: &str) {
    block_on(service.apply(issues_trigger(service, agent), "fgw_secret")).expect("apply");
}

#[test]
fn a_matching_event_makes_one_ticket_for_the_agent_with_a_run_queued() {
    let (harness, service) = harness(None);
    applied(&service, "dev");
    let fired = block_on(service.fire(&default(), &trigger_name("issues"), &event("d1", "opened")))
        .expect("fire");
    let Fired::Created(posted) = fired else {
        panic!("expected a ticket, got {fired:?}");
    };
    assert_eq!(posted.ticket.origin, Origin::Trigger);
    assert_eq!(posted.ticket.agent, Some(agent_name("dev")));
    assert_eq!(posted.ticket.title, "acme/web: It breaks");
    assert!(
        posted
            .ticket
            .description
            .contains("https://github.com/acme/web/issues/7")
    );
    assert!(posted.ticket.description.contains("steps to reproduce"));
    let run = posted.run.expect("a run");
    assert_eq!(run.agent, Some(agent_name("dev")));
    assert_eq!(
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .len(),
        1
    );
}

#[test]
fn a_redelivery_makes_no_second_ticket_and_names_the_first() {
    let (harness, service) = harness(None);
    applied(&service, "dev");
    let name = trigger_name("issues");
    let first = block_on(service.fire(&default(), &name, &event("d1", "opened"))).expect("fire");
    let Fired::Created(posted) = first else {
        panic!("expected a ticket");
    };
    let again = block_on(service.fire(&default(), &name, &event("d1", "opened"))).expect("again");
    assert_eq!(again, Fired::Replayed(posted.ticket.id.clone()));
    assert_eq!(
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .len(),
        1
    );
    // Another delivery of the same event is another ticket.
    let other = block_on(service.fire(&default(), &name, &event("d2", "opened"))).expect("other");
    assert!(matches!(other, Fired::Created(_)));
}

#[test]
fn an_event_the_trigger_does_not_list_is_ignored_and_makes_nothing() {
    let (harness, service) = harness(None);
    applied(&service, "dev");
    let name = trigger_name("issues");
    assert_eq!(
        block_on(service.fire(&default(), &name, &event("d1", "closed"))).expect("fire"),
        Fired::Ignored
    );
    let mut elsewhere = event("d2", "opened");
    elsewhere.repo = "acme/api".to_owned();
    assert_eq!(
        block_on(service.fire(&default(), &name, &elsewhere)).expect("fire"),
        Fired::Ignored
    );
    assert_eq!(
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .len(),
        0
    );
    // An ignored event leaves no record: the same delivery id later still counts.
    assert!(
        block_on(service.fire(&default(), &name, &event("d1", "opened")))
            .is_ok_and(|fired| matches!(fired, Fired::Created(_)))
    );
}

#[test]
fn a_trigger_for_an_unknown_name_or_an_unassigned_agent_is_refused() {
    let (harness, service) = harness(None);
    assert!(matches!(
        block_on(service.fire(&default(), &trigger_name("nope"), &event("d1", "opened"))),
        Err(WorkError::NotFound { .. })
    ));
    block_on(harness.plane.create_agent(
        &default(),
        agent_name("loner"),
        None,
        AgentOverrides::default(),
    ))
    .expect("agent");
    assert!(matches!(
        block_on(service.apply(issues_trigger(&service, "loner"), "fgw_x")),
        Err(WorkError::Conflict(_))
    ));
    assert!(matches!(
        block_on(service.apply(issues_trigger(&service, "ghost"), "fgw_x")),
        Err(WorkError::NotFound { .. })
    ));
}

#[test]
fn triggered_runs_beyond_the_agents_maximum_wait_for_a_free_slot() {
    let (harness, service) = harness(Some(1));
    applied(&service, "dev");
    let name = trigger_name("issues");
    for delivery in ["d1", "d2", "d3"] {
        block_on(service.fire(&default(), &name, &event(delivery, "opened"))).expect("fire");
    }
    let claim = ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 3,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: false,
    };
    let first = block_on(harness.plane.claim_once(&claim))
        .expect("claim")
        .expect("the first run");
    // The agent is at its maximum: the other two stay queued although the runtime has slots.
    assert!(
        block_on(harness.plane.claim_once(&claim))
            .expect("claim")
            .is_none()
    );
    block_on(harness.plane.start(&first.run.id, "rt")).expect("start");
    block_on(
        harness
            .plane
            .complete(&first.run.id, "rt", Completion::succeeded()),
    )
    .expect("complete");
    let second = block_on(harness.plane.claim_once(&claim)).expect("claim");
    assert!(second.is_some(), "a slot freed, the next run starts");
    assert!(
        block_on(harness.plane.claim_once(&claim))
            .expect("claim")
            .is_none()
    );
}

#[test]
fn the_secret_is_kept_apart_and_a_second_apply_keeps_it() {
    let (_harness, service) = harness(None);
    let name = trigger_name("issues");
    let created =
        block_on(service.apply(issues_trigger(&service, "dev"), "fgw_first")).expect("apply");
    assert_eq!(created.secret.as_deref(), Some("fgw_first"));
    let again =
        block_on(service.apply(issues_trigger(&service, "dev"), "fgw_second")).expect("apply");
    assert_eq!(again.secret, None, "an existing trigger shows no secret");
    assert_eq!(
        block_on(service.webhook_secret(&default(), &name))
            .expect("secret")
            .as_deref(),
        Some("fgw_first")
    );
    block_on(service.rotate(&default(), &name, "fgw_third")).expect("rotate");
    assert_eq!(
        block_on(service.webhook_secret(&default(), &name))
            .expect("secret")
            .as_deref(),
        Some("fgw_third")
    );
    block_on(service.delete(&default(), &name)).expect("delete");
    assert_eq!(
        block_on(service.webhook_secret(&default(), &name)).expect("secret"),
        None
    );
    assert!(matches!(
        block_on(service.delete(&default(), &name)),
        Err(WorkError::NotFound { .. })
    ));
}

/// A source that answers from a script: each call takes the next answer and records the etag asked.
struct Scripted {
    answers: std::sync::Mutex<Vec<Result<RepoEvents, WorkError>>>,
    asked: std::sync::Mutex<Vec<Option<String>>>,
}

#[async_trait::async_trait]
impl RepoEventSource for Scripted {
    async fn events(&self, _repo: &str, etag: Option<&str>) -> Result<RepoEvents, WorkError> {
        self.asked.lock().unwrap().push(etag.map(str::to_owned));
        self.answers.lock().unwrap().remove(0)
    }
}

#[allow(clippy::unnecessary_wraps)] // the script holds `Result`s
fn fresh(etag: &str, ids: &[u64]) -> Result<RepoEvents, WorkError> {
    Ok(RepoEvents::Fresh {
        etag: Some(etag.to_owned()),
        events: ids
            .iter()
            .map(|id| (*id, event(&format!("gh-event-{id}"), "opened")))
            .collect(),
    })
}

#[test]
fn the_poll_marks_the_first_read_makes_tickets_for_new_events_and_asks_with_the_etag() {
    let (harness, service) = harness(None);
    applied(&service, "dev");
    let source = Arc::new(Scripted {
        answers: std::sync::Mutex::new(vec![
            fresh("e1", &[10, 9]),
            Ok(RepoEvents::NotModified),
            fresh("e2", &[12, 11, 10]),
            fresh("e3", &[12, 11, 10]),
        ]),
        asked: std::sync::Mutex::default(),
    });
    let poller = TriggerPoller::new(service, harness.plane.clone(), source.clone());
    let tickets = || {
        block_on(harness.plane.tickets(&TicketFilter::default(), 10))
            .expect("tickets")
            .len()
    };
    // The first look is history: nothing is made.
    let report = block_on(poller.poll_once()).expect("poll");
    assert_eq!((report.polled, report.created, tickets()), (1, 0, 0));
    let report = block_on(poller.poll_once()).expect("poll");
    assert_eq!((report.unchanged, report.created, tickets()), (1, 0, 0));
    // Two events newer than the mark: two tickets, oldest first.
    let report = block_on(poller.poll_once()).expect("poll");
    assert_eq!((report.created, tickets()), (2, 2));
    // The same events again (a stale feed): nothing more.
    let report = block_on(poller.poll_once()).expect("poll");
    assert_eq!((report.created, tickets()), (0, 2));
    assert_eq!(
        *source.asked.lock().unwrap(),
        [
            None,
            Some("e1".to_owned()),
            Some("e1".to_owned()),
            Some("e2".to_owned())
        ]
    );
}

#[test]
fn an_unreadable_repository_is_counted_and_the_pass_goes_on() {
    let (harness, service) = harness(None);
    applied(&service, "dev");
    let source = Arc::new(Scripted {
        answers: std::sync::Mutex::new(vec![Err(WorkError::Unavailable("x".to_owned()))]),
        asked: std::sync::Mutex::default(),
    });
    let poller = TriggerPoller::new(service, harness.plane.clone(), source);
    let report = block_on(poller.poll_once()).expect("poll");
    assert_eq!((report.polled, report.failed, report.created), (1, 1, 0));
}
