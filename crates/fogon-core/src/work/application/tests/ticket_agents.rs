//! Agents on tickets (D138, T2.2): who takes a ticket, who it can be given to, and that a run is
//! made and claimed as its ticket's agent.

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

/// An agent of `workspace` with its own provider, model, effort, limits, label and prompt.
fn specialist(workspace: &WorkspaceName, text: &str) -> Agent {
    let mut profile = AgentProfile::new("other-provider");
    profile.model = Some("haiku".to_owned());
    profile.effort = Some("low".to_owned());
    profile.limits_minutes = Some(15);
    profile.limits_tokens = Some(9_000);
    profile.label = Some("gpu".to_owned());
    profile.runtime = Some("rt-b".to_owned());
    profile.system_prompt = Some("You are the specialist.".to_owned());
    let mut agent = Agent::new(workspace.clone(), name(text), profile, 0);
    agent.instructions = "Review security first.".to_owned();
    agent.skills = vec!["security".to_owned()];
    agent
}

fn default_ws() -> WorkspaceName {
    WorkspaceName::default()
}

fn make_specialist(harness: &Harness, text: &str) -> AgentName {
    block_on(harness.plane.put_agent(specialist(&default_ws(), text))).expect("agent");
    block_on(
        harness
            .plane
            .assign_agent(&default_ws(), "fogon", &name(text)),
    )
    .expect("assign");
    name(text)
}

fn backlog_ticket(harness: &Harness) -> Ticket {
    block_on(harness.plane.create_ticket(CreateTicket {
        project: "fogon".to_owned(),
        title: "work".to_owned(),
        description: String::new(),
        origin: Origin::Api,
        send_to_work: false,
    }))
    .expect("ticket")
    .ticket
}

fn claim_any() -> ClaimRequest {
    ClaimRequest {
        runtime: "rt-b".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned(), "other-provider".to_owned()],
        labels: vec!["gpu".to_owned()],
        talk: false,
    }
}

#[test]
fn a_new_ticket_gets_the_default_agent_of_its_project() {
    let harness = Harness::new();
    let by_cli = backlog_ticket(&harness);
    assert_eq!(by_cli.agent, Some(name("fogon-agent")));
    let by_chat = block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post")
    .ticket;
    assert_eq!(by_chat.agent, Some(name("fogon-agent")));
    let stored = block_on(harness.plane.ticket(&by_chat.key)).expect("ticket");
    assert_eq!(stored.agent, Some(name("fogon-agent")));
}

#[test]
fn a_ticket_is_reassigned_only_to_an_agent_assigned_to_its_project() {
    let harness = Harness::new();
    block_on(harness.plane.put_agent(specialist(&default_ws(), "qa"))).expect("agent");
    let ticket = backlog_ticket(&harness);

    let refused = block_on(harness.plane.reassign_ticket(&ticket.key, &name("qa")));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "an agent that exists but is not assigned: {refused:?}"
    );
    let unchanged = block_on(harness.plane.ticket(&ticket.key)).expect("ticket");
    assert_eq!(unchanged.agent, Some(name("fogon-agent")));

    block_on(
        harness
            .plane
            .assign_agent(&default_ws(), "fogon", &name("qa")),
    )
    .expect("assign");
    let moved = block_on(harness.plane.reassign_ticket(&ticket.key, &name("qa"))).expect("move");
    assert_eq!(moved.agent, Some(name("qa")));
    assert_eq!(
        block_on(harness.plane.ticket(&ticket.key))
            .expect("ticket")
            .agent,
        Some(name("qa"))
    );
}

#[test]
fn reassigning_starts_the_new_agent_from_a_clean_session() {
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    let ticket = backlog_ticket(&harness);
    block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");

    // Give the ticket a provider session by running it to its end.
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    block_on(harness.plane.start(&task.run.id, "rt")).expect("start");
    let mut done = Completion::succeeded();
    done.outcome.session = Some("sess-1".to_owned());
    block_on(harness.plane.complete(&task.run.id, "rt", done)).expect("complete");
    let with_session = block_on(harness.plane.ticket(&ticket.key)).expect("ticket");
    assert!(with_session.session.is_some());

    let moved = block_on(harness.plane.reassign_ticket(&ticket.key, &qa)).expect("move");
    assert_eq!(moved.agent, Some(qa));
    assert_eq!(
        moved.session, None,
        "a session belongs to the agent that made it"
    );
}

#[test]
fn assigning_follows_the_workspace_and_the_default_stays_assigned() {
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("workspace");
    block_on(harness.plane.put_agent(specialist(&team(), "abroad"))).expect("agent");
    block_on(harness.plane.put_agent(specialist(&default_ws(), "qa"))).expect("agent");

    // The default agent is assigned with no call.
    assert_eq!(
        block_on(harness.plane.agents_of_project(&default_ws(), "fogon")).expect("list"),
        [name("fogon-agent")]
    );
    // An agent of another workspace cannot be assigned; neither can a project of another one be
    // reached from this workspace.
    let abroad = block_on(
        harness
            .plane
            .assign_agent(&default_ws(), "fogon", &name("abroad")),
    );
    assert!(
        matches!(abroad, Err(WorkError::NotFound { kind: "agent", .. })),
        "{abroad:?}"
    );
    let hidden = block_on(
        harness
            .plane
            .assign_agent(&team(), "fogon", &name("abroad")),
    );
    assert!(
        matches!(
            hidden,
            Err(WorkError::NotFound {
                kind: "project",
                ..
            })
        ),
        "{hidden:?}"
    );

    block_on(
        harness
            .plane
            .assign_agent(&default_ws(), "fogon", &name("qa")),
    )
    .expect("assign");
    assert_eq!(
        block_on(harness.plane.agents_of_project(&default_ws(), "fogon")).expect("list"),
        [name("fogon-agent"), name("qa")]
    );
    assert_eq!(
        block_on(harness.plane.projects_of_agent(&default_ws(), &name("qa"))).expect("list"),
        ["fogon"]
    );
    let default = block_on(harness.plane.unassign_agent(
        &default_ws(),
        "fogon",
        &name("fogon-agent"),
    ));
    assert!(
        matches!(default, Err(WorkError::Conflict(_))),
        "{default:?}"
    );
    block_on(
        harness
            .plane
            .unassign_agent(&default_ws(), "fogon", &name("qa")),
    )
    .expect("unassign");
    assert_eq!(
        block_on(harness.plane.agents_of_project(&default_ws(), "fogon")).expect("list"),
        [name("fogon-agent")]
    );
}

#[test]
fn deleting_an_assigned_agent_removes_its_assignments() {
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    block_on(harness.plane.delete_agent(&default_ws(), &qa)).expect("delete");
    assert_eq!(
        block_on(harness.plane.agents_of_project(&default_ws(), "fogon")).expect("list"),
        [name("fogon-agent")]
    );
    assert!(
        block_on(harness.plane.projects_of_agent(&default_ws(), &qa))
            .expect("list")
            .is_empty()
    );
}

#[test]
fn a_run_of_a_ticket_assigned_to_another_agent_is_made_and_claimed_as_that_agent() {
    let harness = Harness::with_profile(|p| {
        p.model = Some("opus".to_owned());
        p.effort = Some("high".to_owned());
        p.system_prompt = Some("You are the generalist.".to_owned());
    });
    let b = make_specialist(&harness, "specialist");
    let ticket = backlog_ticket(&harness);
    block_on(harness.plane.reassign_ticket(&ticket.key, &b)).expect("move");
    let queued = block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");

    // What the queue reads comes from B's profile, not the project's.
    assert_eq!(queued.requirements.provider, "other-provider");
    assert_eq!(queued.requirements.label.as_deref(), Some("gpu"));
    assert_eq!(queued.requirements.runtime.as_deref(), Some("rt-b"));
    assert_eq!(queued.max_minutes, 15);

    // The default agent's runtime cannot take it; B's can.
    let generalist = ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    };
    assert!(
        block_on(harness.plane.claim_once(&generalist))
            .expect("claim")
            .is_none()
    );
    let task = block_on(harness.plane.claim_once(&claim_any()))
        .expect("claim")
        .expect("a task");
    assert_eq!(task.agent, Some(b));
    let profile = &task.project.profile;
    assert_eq!(profile.provider, "other-provider");
    assert_eq!(profile.model.as_deref(), Some("haiku"));
    assert_eq!(profile.effort.as_deref(), Some("low"));
    assert_eq!(profile.limits_minutes, Some(15));
    assert_eq!(profile.limits_tokens, Some(9_000));
    assert_eq!(
        profile.system_prompt.as_deref(),
        Some("You are the specialist.")
    );
    assert_eq!(task.project.name, "fogon", "the project stays the project");
}

#[test]
fn a_ticket_whose_agent_is_gone_is_claimed_as_the_default_agent() {
    let harness = Harness::with_profile(|p| p.model = Some("opus".to_owned()));
    let b = make_specialist(&harness, "specialist");
    let ticket = backlog_ticket(&harness);
    block_on(harness.plane.reassign_ticket(&ticket.key, &b)).expect("move");
    block_on(harness.plane.delete_agent(&default_ws(), &b)).expect("delete");
    assert_eq!(
        block_on(harness.plane.ticket(&ticket.key))
            .expect("ticket")
            .agent,
        None
    );
    block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    assert_eq!(task.agent, Some(name("fogon-agent")));
    assert_eq!(task.project.profile.model.as_deref(), Some("opus"));
}

#[test]
fn a_project_with_no_agent_runs_with_its_own_profile() {
    // A project written straight to the store (nothing applied it): there is no agent to find.
    let harness = Harness::new();
    let mut profile = AgentProfile::new("claude-code");
    profile.model = Some("sonnet".to_owned());
    let bare = Project::new("bare", KeyPrefix::new("BARE").expect("prefix"), profile);
    block_on(harness.store.put_project(&bare)).expect("project");
    block_on(harness.plane.post_message(PostMessage {
        project: "bare".to_owned(),
        ticket: None,
        text: "work".to_owned(),
        submission_id: None,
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
    assert_eq!(task.agent, None);
    assert_eq!(task.project.profile.model.as_deref(), Some("sonnet"));
}

#[test]
fn the_task_wire_shape_carries_the_agent_only_when_there_is_one() {
    use super::wire::{TaskDto, TicketDto};
    let harness = Harness::new();
    let ticket = backlog_ticket(&harness);
    let json = serde_json::to_value(TicketDto::from(&ticket)).expect("json");
    assert_eq!(json["agent"], "fogon-agent");
    let back =
        Ticket::try_from(serde_json::from_value::<TicketDto>(json).expect("dto")).expect("domain");
    assert_eq!(back, ticket);

    // An older orchestrator sends no agent.
    let mut old = serde_json::to_value(TicketDto::from(&ticket)).expect("json");
    old.as_object_mut().expect("object").remove("agent");
    let old =
        Ticket::try_from(serde_json::from_value::<TicketDto>(old).expect("dto")).expect("domain");
    assert_eq!(old.agent, None);

    let mut bad = TicketDto::from(&ticket);
    bad.agent = Some("Not Valid".to_owned());
    assert!(matches!(
        Ticket::try_from(bad),
        Err(DomainError::Invalid(_))
    ));

    block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    let dto = TaskDto::from(&task);
    let json = serde_json::to_value(&dto).expect("json");
    assert_eq!(json["agent"], "fogon-agent");
    assert_eq!(RunTask::try_from(dto).expect("domain"), task);
    let mut without = json;
    without.as_object_mut().expect("object").remove("agent");
    let older = RunTask::try_from(serde_json::from_value::<TaskDto>(without).expect("dto"))
        .expect("domain");
    assert_eq!(older.agent, None);
}

#[test]
fn naming_a_default_agent_assigns_it_and_an_unknown_one_is_refused() {
    let harness = Harness::new();
    // Not assigned to the project yet.
    block_on(harness.plane.put_agent(specialist(&default_ws(), "helper"))).expect("agent");
    let helper = name("helper");
    let project = block_on(
        harness
            .plane
            .set_default_agent(&default_ws(), "fogon", &helper),
    )
    .expect("default agent");
    assert_eq!(project.default_agent.as_ref(), Some(&helper));
    let assigned =
        block_on(harness.plane.agents_of_project(&default_ws(), "fogon")).expect("assigned");
    assert!(assigned.contains(&helper), "{assigned:?}");
    // The profile of the project is not touched by choosing who takes its tickets.
    let stored = block_on(harness.plane.project_in(&default_ws(), "fogon")).expect("project");
    assert_eq!(stored.default_agent.as_ref(), Some(&helper));
    assert_eq!(stored.profile.provider, project.profile.provider);

    let nobody = block_on(
        harness
            .plane
            .set_default_agent(&default_ws(), "fogon", &name("nobody")),
    );
    assert!(
        matches!(nobody, Err(WorkError::NotFound { kind: "agent", .. })),
        "{nobody:?}"
    );
    let no_project = block_on(
        harness
            .plane
            .set_default_agent(&default_ws(), "nothing", &helper),
    );
    assert!(
        matches!(
            no_project,
            Err(WorkError::NotFound {
                kind: "project",
                ..
            })
        ),
        "{no_project:?}"
    );
}

fn runs_of(harness: &Harness, ticket: &Ticket) -> Vec<Run> {
    let mut runs = block_on(harness.store.runs_of_ticket(&ticket.id)).expect("runs");
    runs.sort_by(|a, b| a.id.cmp(&b.id));
    runs
}

#[test]
fn a_queued_run_stores_the_agent_of_its_ticket_when_it_is_queued() {
    // L51: the snapshot is taken at enqueue, from the ticket's agent.
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    let first = backlog_ticket(&harness);
    let queued = block_on(harness.plane.enqueue(&first.key)).expect("enqueue");
    assert_eq!(queued.agent, Some(name("fogon-agent")));
    let second = backlog_ticket(&harness);
    block_on(harness.plane.reassign_ticket(&second.key, &qa)).expect("move");
    let queued = block_on(harness.plane.enqueue(&second.key)).expect("enqueue");
    assert_eq!(queued.agent, Some(qa));
    let stored = block_on(harness.store.run(&queued.id))
        .expect("run")
        .expect("stored");
    assert_eq!(stored.agent, queued.agent, "the store keeps it");
}

#[test]
fn reassigning_a_ticket_cancels_its_queued_run_and_queues_one_for_the_new_agent() {
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    let ticket = backlog_ticket(&harness);
    let old = block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");
    let before = harness.bus.events().len();
    let wakes = harness.waker.wakes();

    let moved = block_on(harness.plane.reassign_ticket(&ticket.key, &qa)).expect("move");
    assert_eq!(moved.agent, Some(qa.clone()));

    let runs = runs_of(&harness, &ticket);
    assert_eq!(runs.len(), 2);
    let cancelled = runs.iter().find(|r| r.id == old.id).expect("old run");
    assert_eq!(cancelled.status, RunStatus::Cancelled);
    assert_eq!(cancelled.agent, Some(name("fogon-agent")), "its own agent");
    let fresh = runs.iter().find(|r| r.id != old.id).expect("new run");
    assert_eq!(fresh.status, RunStatus::Queued);
    assert_eq!(fresh.agent, Some(qa.clone()));
    // What the queue reads comes from the new agent's profile.
    assert_eq!(fresh.requirements.provider, "other-provider");
    // One event each: the old run ends, the new one is queued.
    let events = harness.bus.events()[before..].to_vec();
    assert_eq!(
        events,
        [
            DomainEvent::RunFinished {
                run: old.id.clone(),
                status: RunStatus::Cancelled
            },
            DomainEvent::RunQueued {
                run: fresh.id.clone(),
                ticket: ticket.key.clone()
            },
        ]
    );
    assert_eq!(harness.waker.wakes(), wakes + 1, "the queue is woken once");
}

#[test]
fn reassigning_while_a_run_is_active_is_refused_and_the_run_keeps_its_agent() {
    // A run that is claimed or running finishes with the agent that started it: the ticket does
    // not move until it is over, and nothing extra is queued.
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    let ticket = backlog_ticket(&harness);
    block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    block_on(harness.plane.start(&task.run.id, "rt")).expect("start");
    let before = harness.bus.events().len();

    let busy = block_on(harness.plane.reassign_ticket(&ticket.key, &qa));
    assert!(matches!(busy, Err(WorkError::Conflict(_))), "{busy:?}");
    let runs = runs_of(&harness, &ticket);
    assert_eq!(runs.len(), 1, "nothing extra is queued");
    assert_eq!(runs[0].status, RunStatus::Running);
    assert_eq!(runs[0].agent, Some(name("fogon-agent")));
    assert_eq!(harness.bus.events().len(), before);
    assert_eq!(
        block_on(harness.plane.ticket(&ticket.key))
            .expect("ticket")
            .agent,
        Some(name("fogon-agent"))
    );
}

#[test]
fn reassigning_a_ticket_with_no_queued_run_changes_the_ticket_and_nothing_else() {
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    let ticket = backlog_ticket(&harness);
    let before = harness.bus.events().len();
    let moved = block_on(harness.plane.reassign_ticket(&ticket.key, &qa)).expect("move");
    assert_eq!(moved.agent, Some(qa));
    assert!(runs_of(&harness, &ticket).is_empty());
    assert_eq!(harness.bus.events().len(), before, "no event, no run");
}

#[test]
fn the_agent_of_a_run_is_the_one_it_was_queued_for_not_the_one_its_ticket_names_now() {
    let harness = Harness::new();
    let qa = make_specialist(&harness, "qa");
    let ticket = backlog_ticket(&harness);
    let queued = block_on(harness.plane.enqueue(&ticket.key)).expect("enqueue");
    // The ticket is moved behind the plane's back (the store, as a sync or an old build would).
    let mut moved = block_on(harness.plane.ticket(&ticket.key)).expect("ticket");
    moved.agent = Some(qa);
    block_on(harness.store.commit(Changes {
        tickets: vec![moved],
        ..Changes::default()
    }))
    .expect("write");
    assert_eq!(
        block_on(harness.plane.agent_of_run(&queued)).expect("agent"),
        Some(name("fogon-agent"))
    );
}
