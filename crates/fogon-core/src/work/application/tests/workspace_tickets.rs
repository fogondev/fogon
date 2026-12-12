//! Workspace tickets through the use cases (S5, D142, T7.1): their own key and counter, the parent
//! and its children (two levels), the derived state, and no code run for a workspace ticket.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

fn team() -> WorkspaceName {
    WorkspaceName::new("team").expect("name")
}

fn prefix(text: &str) -> KeyPrefix {
    KeyPrefix::new(text).expect("prefix")
}

fn key(text: &str) -> TicketKey {
    text.parse().expect("key")
}

/// A harness whose `default` workspace takes `ACME` tickets.
fn harness() -> Harness {
    let harness = Harness::new();
    block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(prefix("ACME"))),
    )
    .expect("prefix");
    harness
}

fn workspace_ticket(harness: &Harness, title: &str) -> WorkspaceTicketView {
    block_on(harness.plane.create_workspace_ticket(
        &default(),
        CreateWorkspaceTicket {
            title: title.to_owned(),
            description: "macro description".to_owned(),
            origin: Origin::Cli,
        },
    ))
    .expect("workspace ticket")
}

fn child(harness: &Harness, title: &str, parent: &str) -> Result<Posted, WorkError> {
    block_on(harness.plane.create_ticket_under(
        CreateTicket {
            project: "fogon".to_owned(),
            title: title.to_owned(),
            description: String::new(),
            origin: Origin::Cli,
            send_to_work: false,
        },
        Some(&key(parent)),
    ))
}

fn set_status(harness: &Harness, ticket: &Ticket, status: TicketStatus) {
    let mut moved = block_on(harness.plane.ticket(&ticket.key)).expect("fresh");
    // The state table is a person's path; the tests put a child where they need it directly.
    moved.status = status;
    block_on(harness.store.commit(Changes {
        tickets: vec![moved],
        ..Changes::default()
    }))
    .expect("set the status");
}

#[test]
fn a_workspace_prefix_is_validated_like_a_project_prefix_and_unique_across_projects_and_workspaces()
{
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("team");
    assert!(
        KeyPrefix::new("a").is_err(),
        "validated as a project prefix is"
    );
    let taken = block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(prefix("FOGO"))),
    );
    assert!(
        matches!(taken, Err(WorkError::Conflict(_))),
        "a project has FOGO: {taken:?}"
    );
    block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(prefix("ACME"))),
    )
    .expect("free");
    let twice = block_on(
        harness
            .plane
            .set_workspace_key_prefix(&team(), Some(prefix("ACME"))),
    );
    assert!(matches!(twice, Err(WorkError::Conflict(_))), "{twice:?}");
    // And the other way: a project may not take a workspace's prefix.
    let project = Project::new(
        "acme-site",
        prefix("ACME"),
        AgentProfile::new("claude-code"),
    );
    let refused = block_on(harness.plane.apply_project(project));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    let unknown = block_on(harness.plane.set_workspace_key_prefix(
        &WorkspaceName::new("nope").expect("name"),
        Some(prefix("NOPE")),
    ));
    assert!(matches!(unknown, Err(WorkError::NotFound { .. })));
    let workspace = block_on(harness.plane.workspace(&default()))
        .expect("read")
        .expect("ws");
    assert_eq!(workspace.key_prefix, Some(prefix("ACME")));
}

#[test]
fn workspace_tickets_get_their_own_keys_from_their_own_counter_and_list_newest_first() {
    let harness = harness();
    // A project ticket first: it must not move the workspace counter.
    block_on(harness.plane.create_ticket(CreateTicket {
        project: "fogon".to_owned(),
        title: "code".to_owned(),
        description: String::new(),
        origin: Origin::Cli,
        send_to_work: false,
    }))
    .expect("project ticket");
    let first = workspace_ticket(&harness, "Plan the launch");
    harness.clock.advance(10);
    let second = workspace_ticket(&harness, "Second epic");
    assert_eq!(first.ticket.key.to_string(), "ACME-1");
    assert_eq!(second.ticket.key.to_string(), "ACME-2");
    assert_eq!(first.status, TicketStatus::Backlog);
    assert_eq!(first.ticket.workspace, default());
    assert_eq!(first.ticket.origin, Origin::Cli);
    let listed = block_on(harness.plane.workspace_tickets_in(&default(), None, 10)).expect("list");
    assert_eq!(
        listed
            .iter()
            .map(|v| v.ticket.key.to_string())
            .collect::<Vec<_>>(),
        ["ACME-2", "ACME-1"]
    );
    let only_done = block_on(harness.plane.workspace_tickets_in(
        &default(),
        Some(TicketStatus::Done),
        10,
    ))
    .expect("filter");
    assert!(only_done.is_empty());
    // They are not in the project's list, and a project ticket is not in theirs.
    let project_side = block_on(harness.plane.tickets(&TicketFilter::default(), 10)).expect("p");
    assert_eq!(project_side.len(), 1);
    assert_eq!(
        project_side[0].key.to_string(),
        "FOGO-1",
        "its own counter, untouched"
    );
    // Another workspace sees none of them.
    block_on(harness.plane.create_workspace(team())).expect("team");
    assert!(
        block_on(harness.plane.workspace_tickets_in(&team(), None, 10))
            .expect("team list")
            .is_empty()
    );
    let hidden = block_on(harness.plane.workspace_ticket_in(&team(), &key("ACME-1")));
    assert!(matches!(hidden, Err(WorkError::NotFound { .. })));
}

#[test]
fn a_workspace_without_a_prefix_takes_no_ticket_and_its_prefix_is_fixed_once_it_has_tickets() {
    let harness = Harness::new();
    let refused = block_on(harness.plane.create_workspace_ticket(
        &default(),
        CreateWorkspaceTicket {
            title: "t".to_owned(),
            description: String::new(),
            origin: Origin::Cli,
        },
    ));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(prefix("ACME"))),
    )
    .expect("set");
    workspace_ticket(&harness, "first");
    let changed = block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(prefix("CORP"))),
    );
    assert!(
        matches!(changed, Err(WorkError::Conflict(_))),
        "{changed:?}"
    );
    block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(prefix("ACME"))),
    )
    .expect("the same prefix is a no-op");
}

#[test]
fn a_project_ticket_names_a_workspace_parent_and_the_parent_lists_its_children() {
    let harness = harness();
    let parent = workspace_ticket(&harness, "Checkout revamp");
    let made = child(&harness, "Api part", "ACME-1").expect("child");
    assert_eq!(made.ticket.parent, Some(key("ACME-1")));
    let stored = block_on(harness.plane.ticket(&made.ticket.key)).expect("stored");
    assert_eq!(stored.parent, Some(key("ACME-1")));
    let view = block_on(
        harness
            .plane
            .workspace_ticket_in(&default(), &parent.ticket.key),
    )
    .expect("view");
    assert_eq!(view.children.len(), 1);
    assert_eq!(view.children[0].key, made.ticket.key);
    // A ticket made without a parent stays without one (the old behavior).
    let plain = block_on(harness.plane.create_ticket(CreateTicket {
        project: "fogon".to_owned(),
        title: "plain".to_owned(),
        description: String::new(),
        origin: Origin::Cli,
        send_to_work: false,
    }))
    .expect("plain");
    assert_eq!(plain.ticket.parent, None);
}

#[test]
fn only_two_levels_exist_a_project_ticket_is_never_a_parent_and_a_parent_never_crosses_workspaces()
{
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    let first = child(&harness, "child", "ACME-1").expect("child");
    // A child of a child: the parent is a project ticket.
    let grandchild = child(&harness, "grandchild", &first.ticket.key.to_string());
    assert!(
        matches!(grandchild, Err(WorkError::Domain(DomainError::Invalid(_)))),
        "{grandchild:?}"
    );
    // A parent that does not exist.
    assert!(matches!(
        child(&harness, "orphan", "ACME-99"),
        Err(WorkError::NotFound { .. })
    ));
    // A parent of another workspace.
    block_on(harness.plane.create_workspace(team())).expect("team");
    block_on(
        harness
            .plane
            .set_workspace_key_prefix(&team(), Some(prefix("TEAM"))),
    )
    .expect("prefix");
    block_on(harness.plane.create_workspace_ticket(
        &team(),
        CreateWorkspaceTicket {
            title: "other".to_owned(),
            description: String::new(),
            origin: Origin::Cli,
        },
    ))
    .expect("team ticket");
    assert!(matches!(
        child(&harness, "crossing", "TEAM-1"),
        Err(WorkError::NotFound { .. })
    ));
    // Nothing was created by the refusals.
    let all = block_on(harness.plane.tickets(&TicketFilter::default(), 50)).expect("all");
    assert_eq!(all.len(), 1);
}

#[test]
fn a_cancelled_parent_without_children_takes_none() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    block_on(harness.plane.move_workspace_ticket(
        &default(),
        &key("ACME-1"),
        TicketStatus::Cancelled,
    ))
    .expect("cancel");
    let refused = child(&harness, "late", "ACME-1");
    assert!(matches!(refused, Err(WorkError::Domain(_))), "{refused:?}");
}

#[test]
fn the_status_of_a_parent_is_done_exactly_when_every_child_is_done() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    let a = child(&harness, "a", "ACME-1").expect("a").ticket;
    let b = child(&harness, "b", "ACME-1").expect("b").ticket;
    let state = |h: &Harness| {
        block_on(h.plane.workspace_ticket_in(&default(), &key("ACME-1")))
            .expect("view")
            .status
    };
    assert_eq!(state(&harness), TicketStatus::Backlog);
    set_status(&harness, &a, TicketStatus::Done);
    assert_ne!(
        state(&harness),
        TicketStatus::Done,
        "one of two done is not done"
    );
    assert_eq!(
        state(&harness),
        TicketStatus::InProgress,
        "the work started"
    );
    let b = block_on(harness.plane.ticket(&b.key)).expect("b");
    set_status(&harness, &b, TicketStatus::Done);
    assert_eq!(state(&harness), TicketStatus::Done);
    // A new child reopens it: a parent with no ticket left undone is the only done one.
    child(&harness, "c", "ACME-1").expect("c");
    assert_ne!(state(&harness), TicketStatus::Done);
    // The listing shows the derived state too, and filters by it.
    let in_progress = block_on(harness.plane.workspace_tickets_in(
        &default(),
        Some(TicketStatus::InProgress),
        10,
    ))
    .expect("filter");
    assert_eq!(in_progress.len(), 1);
}

#[test]
fn a_parent_in_progress_blocked_or_todo_takes_the_state_of_its_children() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    let a = child(&harness, "a", "ACME-1").expect("a").ticket;
    let b = child(&harness, "b", "ACME-1").expect("b").ticket;
    let state = |h: &Harness| {
        block_on(h.plane.workspace_ticket_in(&default(), &key("ACME-1")))
            .expect("view")
            .status
    };
    set_status(&harness, &a, TicketStatus::Todo);
    assert_eq!(state(&harness), TicketStatus::Todo);
    set_status(&harness, &a, TicketStatus::Blocked);
    assert_eq!(
        state(&harness),
        TicketStatus::Blocked,
        "blocked and none in progress"
    );
    set_status(&harness, &b, TicketStatus::InProgress);
    assert_eq!(
        state(&harness),
        TicketStatus::InProgress,
        "in progress wins over blocked"
    );
}

#[test]
fn a_manual_move_of_a_parent_with_children_is_refused_and_one_without_is_a_normal_move() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    workspace_ticket(&harness, "Lonely");
    child(&harness, "a", "ACME-1").expect("a");
    let refused = block_on(harness.plane.move_workspace_ticket(
        &default(),
        &key("ACME-1"),
        TicketStatus::Cancelled,
    ));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    // Without children, the table applies as for a project ticket (backlog goes to cancelled).
    let moved = block_on(harness.plane.move_workspace_ticket(
        &default(),
        &key("ACME-2"),
        TicketStatus::Cancelled,
    ))
    .expect("move");
    assert_eq!(moved.status, TicketStatus::Cancelled);
    let invalid = block_on(harness.plane.move_workspace_ticket(
        &default(),
        &key("ACME-2"),
        TicketStatus::Done,
    ));
    assert!(matches!(
        invalid,
        Err(WorkError::Domain(DomainError::TicketTransition { .. }))
    ));
}

#[test]
fn a_workspace_ticket_is_never_sent_to_work_and_no_run_starts_from_one() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    let todo = block_on(harness.plane.move_workspace_ticket(
        &default(),
        &key("ACME-1"),
        TicketStatus::Todo,
    ));
    assert!(matches!(todo, Err(WorkError::Conflict(_))), "{todo:?}");
    let enqueue = block_on(harness.plane.enqueue(&key("ACME-1")));
    assert!(
        matches!(enqueue, Err(WorkError::Conflict(_))),
        "{enqueue:?}"
    );
    let moved_as_project_ticket = block_on(
        harness
            .plane
            .move_ticket(&key("ACME-1"), TicketStatus::Todo),
    );
    assert!(matches!(
        moved_as_project_ticket,
        Err(WorkError::Conflict(_))
    ));
    let posted = block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: Some(key("ACME-1")),
        text: "do it".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }));
    assert!(matches!(posted, Err(WorkError::Conflict(_))), "{posted:?}");
    assert!(
        block_on(harness.store.runs_in(&RunStatus::ALL))
            .expect("runs")
            .is_empty(),
        "no run was queued"
    );
    let claimed = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 4,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: false,
    }))
    .expect("claim");
    assert!(claimed.is_none(), "a runtime finds nothing to run");
    let still = block_on(
        harness
            .plane
            .workspace_ticket_in(&default(), &key("ACME-1")),
    )
    .expect("view");
    assert_eq!(still.status, TicketStatus::Backlog);
}

#[test]
fn a_parent_never_makes_its_children_run_and_a_child_is_a_normal_project_ticket() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    let made = child(&harness, "a", "ACME-1").expect("a").ticket;
    // The child works like any project ticket: it can be sent to work.
    let run = block_on(harness.plane.enqueue(&made.key)).expect("enqueue the child");
    assert_eq!(run.ticket, made.id);
    let view = block_on(
        harness
            .plane
            .workspace_ticket_in(&default(), &key("ACME-1")),
    )
    .expect("view");
    assert_eq!(view.status, TicketStatus::Todo);
}

#[test]
fn creating_a_workspace_ticket_tells_the_bus() {
    let harness = harness();
    workspace_ticket(&harness, "Epic");
    assert!(harness.bus.events().iter().any(
        |e| matches!(e, DomainEvent::TicketCreated { ticket } if ticket.to_string() == "ACME-1")
    ));
    assert_eq!(
        block_on(harness.plane.workspace_of_ticket(&key("ACME-1"))).expect("owner"),
        Some(default())
    );
}

#[test]
fn derive_parent_status_covers_every_combination_the_design_names() {
    use TicketStatus::{Backlog, Blocked, Cancelled, Done, InProgress, InReview, Todo};
    assert_eq!(
        derive_parent_status(&[]),
        None,
        "no children: the stored state stands"
    );
    assert_eq!(derive_parent_status(&[Done, Done]), Some(Done));
    assert_eq!(
        derive_parent_status(&[Done, Cancelled]),
        Some(InProgress),
        "a cancelled child is not done"
    );
    assert_eq!(
        derive_parent_status(&[Cancelled, Cancelled]),
        Some(Cancelled)
    );
    assert_eq!(derive_parent_status(&[Todo, Todo]), Some(Todo));
    assert_eq!(derive_parent_status(&[Backlog, Backlog]), Some(Backlog));
    assert_eq!(derive_parent_status(&[Backlog, Todo]), Some(Todo));
    assert_eq!(derive_parent_status(&[Todo, InProgress]), Some(InProgress));
    assert_eq!(
        derive_parent_status(&[Blocked, InProgress]),
        Some(InProgress)
    );
    assert_eq!(derive_parent_status(&[Blocked, Todo]), Some(Blocked));
    assert_eq!(derive_parent_status(&[InReview, Todo]), Some(InReview));
    assert_eq!(derive_parent_status(&[InReview, Done]), Some(InReview));
    assert_eq!(derive_parent_status(&[Done, Backlog]), Some(InProgress));
}
