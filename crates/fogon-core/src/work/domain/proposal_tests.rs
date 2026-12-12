//! Unit tests of the proposal rules (S9, T5.4).

use super::*;

fn criteria() -> Vec<String> {
    vec!["it works".to_owned()]
}

#[test]
fn a_proposed_ticket_is_trimmed_and_needs_a_title_and_criteria() {
    let ticket = ProposedTicket::new("  Fix login  ", "  why  ", &criteria()).expect("valid");
    assert_eq!(
        (ticket.title.as_str(), ticket.description.as_str()),
        ("Fix login", "why")
    );
    assert!(ProposedTicket::new("   ", "", &criteria()).is_err());
    assert!(ProposedTicket::new("a\nb", "", &criteria()).is_err());
    assert!(ProposedTicket::new("t", "", &[]).is_err());
    assert!(ProposedTicket::new("t", "", &["  ".to_owned()]).is_err());
}

#[test]
fn a_proposed_ticket_is_bounded() {
    let long = "x".repeat(MAX_PROPOSED_TITLE_CHARS + 1);
    assert!(ProposedTicket::new(&long, "", &criteria()).is_err());
    assert!(ProposedTicket::new(&"x".repeat(MAX_PROPOSED_TITLE_CHARS), "", &criteria()).is_ok());
    let big = "x".repeat(MAX_PROPOSED_DESCRIPTION_BYTES + 1);
    assert!(ProposedTicket::new("t", &big, &criteria()).is_err());
    let many = vec!["c".to_owned(); MAX_CRITERIA + 1];
    assert!(ProposedTicket::new("t", "", &many).is_err());
    let wide = vec!["c".repeat(MAX_CRITERION_CHARS + 1)];
    assert!(ProposedTicket::new("t", "", &wide).is_err());
}

#[test]
fn the_ticket_description_carries_the_criteria() {
    let ticket = ProposedTicket::new("t", "Do it.", &["a".to_owned(), "b".to_owned()]).expect("v");
    assert_eq!(
        ticket.ticket_description(),
        "Do it.\n\nAcceptance criteria:\n- a\n- b"
    );
    let bare = ProposedTicket::new("t", "", &criteria()).expect("v");
    assert_eq!(
        bare.ticket_description(),
        "Acceptance criteria:\n- it works"
    );
}

#[test]
fn a_proposal_takes_at_most_ten_children_and_starts_pending() {
    let ticket = ProposedTicket::new("t", "", &criteria()).expect("v");
    let child = ProposedChild::new("api", "c", "", &criteria()).expect("child");
    let made = TicketProposal::pending(
        ProposalId::new("p"),
        ConversationId::new("c"),
        ticket.clone(),
        vec![child.clone(); MAX_CHILDREN],
        5,
    )
    .expect("ok");
    assert_eq!(made.status, ProposalStatus::Pending);
    assert!(made.tickets.is_empty() && made.decided_at.is_none());
    assert!(
        TicketProposal::pending(
            ProposalId::new("p"),
            ConversationId::new("c"),
            ticket,
            vec![child; MAX_CHILDREN + 1],
            5,
        )
        .is_err()
    );
    assert!(ProposedChild::new(" ", "c", "", &criteria()).is_err());
}

#[test]
fn a_status_reads_back_by_its_stored_name() {
    for status in [
        ProposalStatus::Pending,
        ProposalStatus::Confirmed,
        ProposalStatus::Rejected,
    ] {
        assert_eq!(ProposalStatus::parse(status.as_str()), Ok(status));
    }
    assert!(ProposalStatus::parse("maybe").is_err());
}
