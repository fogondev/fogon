//! Ticket proposals through the use cases (S9, T5.4, D145, D152): a proposal makes no ticket,
//! a person's confirmation makes exactly one (linked to the conversation, with a clean run), and a
//! deleted agent closes its conversations.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

fn open_in(harness: &Harness, agent: &str, project: Option<&str>) -> Conversation {
    block_on(harness.plane.open_conversation(
        &default(),
        OpenConversation {
            agent: AgentName::new(agent).expect("agent"),
            project: project.map(str::to_owned),
            title: None,
        },
    ))
    .expect("open")
}

fn open(harness: &Harness) -> Conversation {
    open_in(harness, "fogon-agent", Some("fogon"))
}

fn proposal(title: &str) -> ProposeTicket {
    ProposeTicket {
        title: title.to_owned(),
        description: "Why it matters.".to_owned(),
        acceptance_criteria: vec!["it works".to_owned(), "it is tested".to_owned()],
        children: Vec::new(),
    }
}

fn propose(harness: &Harness, id: &ConversationId, title: &str) -> TicketProposal {
    block_on(
        harness
            .plane
            .propose_ticket(&default(), id, proposal(title)),
    )
    .expect("propose")
}

fn tickets(harness: &Harness) -> Vec<Ticket> {
    block_on(harness.plane.tickets(&TicketFilter::default(), 50)).expect("tickets")
}

fn confirm(
    harness: &Harness,
    c: &ConversationId,
    p: &ProposalId,
) -> Result<ProposalView, WorkError> {
    block_on(harness.plane.confirm_proposal(&default(), c, p))
}

#[test]
fn a_proposal_is_stored_with_the_conversation_and_creates_no_ticket_and_no_run() {
    let harness = Harness::new();
    let conversation = open(&harness);
    let made = propose(&harness, &conversation.id, "  Add a retry  ");
    assert_eq!(made.status, ProposalStatus::Pending);
    assert_eq!(made.ticket.title, "Add a retry");
    assert_eq!(made.conversation, conversation.id);
    assert!(tickets(&harness).is_empty(), "a proposal is not a ticket");
    assert!(
        block_on(harness.store.runs_in(&RunStatus::ALL))
            .expect("runs")
            .is_empty(),
        "and queues no run"
    );
    let listed = block_on(harness.plane.proposals_in(&default(), &conversation.id)).expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].proposal, made);
    assert!(listed[0].tickets.is_empty());
}

#[test]
fn a_proposal_is_validated_and_bounded() {
    let harness = Harness::new();
    let conversation = open(&harness);
    let bad = |mut p: ProposeTicket, edit: fn(&mut ProposeTicket)| {
        edit(&mut p);
        block_on(
            harness
                .plane
                .propose_ticket(&default(), &conversation.id, p),
        )
    };
    assert!(matches!(
        bad(proposal("t"), |p| p.title = " ".into()),
        Err(WorkError::Domain(_))
    ));
    assert!(matches!(
        bad(proposal("t"), |p| p.acceptance_criteria.clear()),
        Err(WorkError::Domain(_))
    ));
    assert!(matches!(
        bad(proposal("t"), |p| p.description =
            "x".repeat(MAX_PROPOSED_DESCRIPTION_BYTES + 1)),
        Err(WorkError::Domain(_))
    ));
    for n in 0..MAX_PENDING_PROPOSALS {
        propose(&harness, &conversation.id, &format!("t{n}"));
    }
    assert!(matches!(
        block_on(
            harness
                .plane
                .propose_ticket(&default(), &conversation.id, proposal("one more"))
        ),
        Err(WorkError::Conflict(_))
    ));
}

#[test]
fn children_are_refused_from_a_project_agent() {
    let harness = Harness::new();
    let conversation = open(&harness);
    let mut with_children = proposal("t");
    with_children.children.push(ProposeChild {
        project: "fogon".to_owned(),
        title: "c".to_owned(),
        description: String::new(),
        acceptance_criteria: vec!["ok".to_owned()],
    });
    let refused = block_on(harness.plane.propose_ticket(
        &default(),
        &conversation.id,
        with_children,
    ));
    assert!(
        matches!(refused, Err(WorkError::Domain(DomainError::Invalid(_)))),
        "{refused:?}"
    );
}

#[test]
fn a_workspace_agent_proposes_children_and_confirming_creates_the_parent_and_the_children_together()
{
    let harness = Harness::new();
    block_on(
        harness
            .plane
            .set_workspace_key_prefix(&default(), Some(KeyPrefix::new("ACME").expect("prefix"))),
    )
    .expect("prefix");
    let conversation = open_in(&harness, "fogon-agent", None);
    // No children: a whole-workspace proposal names the projects it is for.
    assert!(matches!(
        block_on(
            harness
                .plane
                .propose_ticket(&default(), &conversation.id, proposal("parent"))
        ),
        Err(WorkError::Domain(_))
    ));
    let mut parent = proposal("Split the work");
    parent.children = vec![ProposeChild {
        project: "fogon".to_owned(),
        title: "Do the api part".to_owned(),
        description: "api".to_owned(),
        acceptance_criteria: vec!["api ok".to_owned()],
    }];
    let made = block_on(
        harness
            .plane
            .propose_ticket(&default(), &conversation.id, parent),
    )
    .expect("propose");
    assert_eq!(made.children.len(), 1);
    assert!(tickets(&harness).is_empty());
    let confirmed = confirm(&harness, &conversation.id, &made.id).expect("confirm");
    assert_eq!(
        confirmed.tickets.len(),
        1,
        "the children are the project tickets"
    );
    assert_eq!(confirmed.tickets[0].title, "Do the api part");
    assert_eq!(confirmed.tickets[0].project, "fogon");
    // The parent is a workspace ticket with its own key; the child names it.
    let key: TicketKey = "ACME-1".parse().expect("key");
    assert_eq!(confirmed.parent.as_ref(), Some(&key));
    assert_eq!(confirmed.tickets[0].parent.as_ref(), Some(&key));
    let parent = block_on(harness.plane.workspace_ticket_in(&default(), &key)).expect("parent");
    assert_eq!(parent.ticket.title, "Split the work");
    assert_eq!(parent.ticket.origin, Origin::Conversation);
    assert_eq!(parent.ticket.conversation.as_ref(), Some(&conversation.id));
    assert_eq!(parent.children.len(), 1);
    assert_eq!(parent.status, TicketStatus::Todo, "derived from its child");
    assert_eq!(
        block_on(harness.store.runs_in(&RunStatus::ALL))
            .expect("runs")
            .len(),
        1,
        "one code run, for the child; the parent has none"
    );
}

#[test]
fn confirming_a_workspace_proposal_without_a_ticket_prefix_creates_the_children_alone() {
    // A workspace without a ticket prefix has no workspace tickets: confirming keeps doing what
    // it did before workspace tickets (T5.4), the children with no parent.
    let harness = Harness::new();
    let conversation = open_in(&harness, "fogon-agent", None);
    let mut parent = proposal("Split the work");
    parent.children = vec![ProposeChild {
        project: "fogon".to_owned(),
        title: "Do the api part".to_owned(),
        description: "api".to_owned(),
        acceptance_criteria: vec!["api ok".to_owned()],
    }];
    let made = block_on(
        harness
            .plane
            .propose_ticket(&default(), &conversation.id, parent),
    )
    .expect("propose");
    let confirmed = confirm(&harness, &conversation.id, &made.id).expect("confirmed");
    assert_eq!(confirmed.proposal.status, ProposalStatus::Confirmed);
    let made = tickets(&harness);
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0].title, "Do the api part");
    assert_eq!(made[0].parent, None, "no workspace ticket to hang it from");
    assert_eq!(
        block_on(harness.store.runs_in(&RunStatus::ALL))
            .expect("runs")
            .len(),
        1,
        "and its run"
    );
}

#[test]
fn confirming_creates_exactly_one_ticket_linked_to_the_conversation_and_a_clean_run() {
    let harness = Harness::new();
    let conversation = open(&harness);
    block_on(harness.plane.post_conversation_message(
        &default(),
        &conversation.id,
        "secret transcript text",
    ))
    .expect("post");
    let made = propose(&harness, &conversation.id, "Add a retry");
    let confirmed = confirm(&harness, &conversation.id, &made.id).expect("confirm");
    assert_eq!(confirmed.proposal.status, ProposalStatus::Confirmed);
    assert_eq!(confirmed.tickets.len(), 1);
    let ticket = &confirmed.tickets[0];
    assert_eq!(ticket.title, "Add a retry");
    assert_eq!(ticket.origin, Origin::Conversation);
    assert_eq!(ticket.conversation.as_ref(), Some(&conversation.id));
    assert_eq!(ticket.agent, Some(conversation.agent.clone()));
    assert_eq!(ticket.status, TicketStatus::Todo);
    assert!(ticket.description.contains("Why it matters."));
    assert!(ticket.description.contains("- it works\n- it is tested"));
    assert_eq!(tickets(&harness).len(), 1, "exactly one ticket");
    // The stored ticket carries the link too.
    let stored = block_on(harness.plane.ticket_by_id(&ticket.id)).expect("ticket");
    assert_eq!(stored.conversation.as_ref(), Some(&conversation.id));

    // The work run: queued, with no session and no transcript.
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: false,
    }))
    .expect("claim")
    .expect("a work run");
    assert_eq!(task.ticket.id, ticket.id);
    assert!(task.session.is_none(), "no --resume");
    assert!(task.messages.is_empty(), "no transcript");
    assert!(
        !task.ticket.description.contains("secret transcript text"),
        "the prompt comes from the ticket only"
    );
}

#[test]
fn confirming_twice_is_a_conflict_and_never_a_second_ticket() {
    let harness = Harness::new();
    let conversation = open(&harness);
    let made = propose(&harness, &conversation.id, "Once");
    confirm(&harness, &conversation.id, &made.id).expect("first");
    let again = confirm(&harness, &conversation.id, &made.id);
    assert!(matches!(again, Err(WorkError::Conflict(_))), "{again:?}");
    assert_eq!(tickets(&harness).len(), 1);
    let rejected = block_on(
        harness
            .plane
            .reject_proposal(&default(), &conversation.id, &made.id),
    );
    assert!(matches!(rejected, Err(WorkError::Conflict(_))));
}

#[test]
fn a_closed_conversation_confirms_nothing_but_its_proposals_can_still_be_rejected() {
    let harness = Harness::new();
    let conversation = open(&harness);
    let made = propose(&harness, &conversation.id, "Left behind");
    let other = propose(&harness, &conversation.id, "Also left");
    block_on(
        harness
            .plane
            .close_conversation(&default(), &conversation.id),
    )
    .expect("close");
    let confirmed = confirm(&harness, &conversation.id, &made.id);
    assert!(
        matches!(confirmed, Err(WorkError::Conflict(_))),
        "{confirmed:?}"
    );
    assert!(tickets(&harness).is_empty());
    block_on(
        harness
            .plane
            .reject_proposal(&default(), &conversation.id, &other.id),
    )
    .expect("a closed conversation's proposal can be rejected");
}

#[test]
fn a_rejected_proposal_creates_nothing_and_cannot_be_confirmed() {
    let harness = Harness::new();
    let conversation = open(&harness);
    let made = propose(&harness, &conversation.id, "Nope");
    let rejected = block_on(
        harness
            .plane
            .reject_proposal(&default(), &conversation.id, &made.id),
    )
    .expect("reject");
    assert_eq!(rejected.proposal.status, ProposalStatus::Rejected);
    assert!(rejected.proposal.decided_at.is_some());
    assert!(tickets(&harness).is_empty());
    assert!(matches!(
        confirm(&harness, &conversation.id, &made.id),
        Err(WorkError::Conflict(_))
    ));
    assert!(tickets(&harness).is_empty());
}

#[test]
fn a_proposal_of_another_conversation_or_workspace_is_not_found() {
    let harness = Harness::new();
    let one = open(&harness);
    let other = open(&harness);
    let made = propose(&harness, &one.id, "Mine");
    assert!(matches!(
        confirm(&harness, &other.id, &made.id),
        Err(WorkError::NotFound { .. })
    ));
    let stranger = WorkspaceName::new("team").expect("name");
    block_on(harness.plane.create_workspace(stranger.clone())).expect("workspace");
    assert!(matches!(
        block_on(harness.plane.confirm_proposal(&stranger, &one.id, &made.id)),
        Err(WorkError::NotFound { .. })
    ));
}

#[test]
fn deleting_an_agent_closes_its_conversations_as_read_only_history() {
    let harness = Harness::new();
    let helper = AgentName::new("helper").expect("agent");
    block_on(harness.plane.put_agent(Agent::new(
        default(),
        helper.clone(),
        AgentProfile::new("claude-code"),
        1,
    )))
    .expect("agent");
    block_on(harness.plane.assign_agent(&default(), "fogon", &helper)).expect("assign");
    let conversation = open_in(&harness, "helper", Some("fogon"));
    block_on(
        harness
            .plane
            .post_conversation_message(&default(), &conversation.id, "hi"),
    )
    .expect("post");
    let pending = propose(&harness, &conversation.id, "Left behind");
    let turn = block_on(
        harness
            .plane
            .conversation_turns_in(&default(), &conversation.id),
    )
    .expect("turns");
    assert_eq!(turn.len(), 1);

    block_on(harness.plane.delete_agent(&default(), &helper)).expect("delete");

    let after = block_on(harness.plane.conversation_in(&default(), &conversation.id)).expect("get");
    assert_eq!(after.status, ConversationStatus::Closed);
    assert!(after.agent_deleted);
    // History is still there.
    let messages = block_on(harness.plane.conversation_messages_in(
        &default(),
        &conversation.id,
        0,
        10,
    ))
    .expect("history");
    assert_eq!(messages.len(), 1);
    // Posting answers agent_deleted.
    let posted = block_on(harness.plane.post_conversation_message(
        &default(),
        &conversation.id,
        "again",
    ));
    assert!(
        matches!(posted, Err(WorkError::Domain(DomainError::AgentDeleted))),
        "{posted:?}"
    );
    // The queued turn was cancelled.
    let turns = block_on(
        harness
            .plane
            .conversation_turns_in(&default(), &conversation.id),
    )
    .expect("turns");
    assert!(turns.iter().all(|t| t.status.is_final()), "{turns:?}");
    // A pending proposal can no longer be confirmed, nor a new one made.
    assert!(matches!(
        confirm(&harness, &conversation.id, &pending.id),
        Err(WorkError::Domain(DomainError::AgentDeleted))
    ));
    assert!(matches!(
        block_on(
            harness
                .plane
                .propose_ticket(&default(), &conversation.id, proposal("x"))
        ),
        Err(WorkError::Domain(DomainError::AgentDeleted))
    ));
    assert!(tickets(&harness).is_empty());
}

#[test]
fn a_new_agent_with_the_same_name_does_not_revive_the_old_conversations() {
    let harness = Harness::new();
    let helper = AgentName::new("helper").expect("agent");
    let make = || {
        block_on(harness.plane.put_agent(Agent::new(
            default(),
            helper.clone(),
            AgentProfile::new("claude-code"),
            1,
        )))
        .expect("agent");
        block_on(harness.plane.assign_agent(&default(), "fogon", &helper)).expect("assign");
    };
    make();
    let old = open_in(&harness, "helper", Some("fogon"));
    block_on(harness.plane.delete_agent(&default(), &helper)).expect("delete");
    make();
    let still = block_on(harness.plane.conversation_in(&default(), &old.id)).expect("get");
    assert_eq!(still.status, ConversationStatus::Closed);
    assert!(still.agent_deleted);
    assert!(matches!(
        block_on(
            harness
                .plane
                .post_conversation_message(&default(), &old.id, "hello?")
        ),
        Err(WorkError::Domain(DomainError::AgentDeleted))
    ));
    // The new agent's conversations are its own and open.
    let fresh = open_in(&harness, "helper", Some("fogon"));
    assert_ne!(fresh.id, old.id);
    assert!(!fresh.agent_deleted);
    block_on(
        harness
            .plane
            .post_conversation_message(&default(), &fresh.id, "hi"),
    )
    .expect("post");
}
