//! Ticket proposals on the state database (migration 34, S9, T5.4). The criteria, the children and
//! the tickets a confirmation made are JSON text; a decision is one conditional update so two
//! decisions of one proposal never both apply (the second finds it no longer pending).

use fogon_core::work::application::wire::ProposedChildDto;
use fogon_core::work::application::{ProposalDecision, WorkError};
use fogon_core::work::domain::{
    ConversationId, ConversationStatus, MAX_PENDING_PROPOSALS, ProposalId, ProposalStatus,
    ProposedChild, ProposedTicket, TicketId, TicketProposal,
};
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteRow;

use crate::schema::{WorkConversations, WorkTicketProposals};
use crate::work::{corrupt, exec, fetch, int, not_found, opt_int, opt_text, text};

const COLUMNS: [WorkTicketProposals; 10] = [
    WorkTicketProposals::Id,
    WorkTicketProposals::Conversation,
    WorkTicketProposals::Status,
    WorkTicketProposals::Title,
    WorkTicketProposals::Description,
    WorkTicketProposals::Criteria,
    WorkTicketProposals::Children,
    WorkTicketProposals::Tickets,
    WorkTicketProposals::CreatedAt,
    WorkTicketProposals::DecidedAt,
];

fn proposal_from(row: &SqliteRow) -> Result<TicketProposal, WorkError> {
    let criteria: Vec<String> =
        serde_json::from_str(&text(row, "criteria")?).map_err(|e| corrupt(&e))?;
    let ticket = ProposedTicket::new(&text(row, "title")?, &text(row, "description")?, &criteria)
        .map_err(|e| corrupt(&e))?;
    let children: Vec<ProposedChildDto> =
        serde_json::from_str(&text(row, "children")?).map_err(|e| corrupt(&e))?;
    let children = children
        .iter()
        .map(|c| ProposedChild::new(&c.project, &c.title, &c.description, &c.acceptance_criteria))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| corrupt(&e))?;
    let tickets: Vec<String> = match opt_text(row, "tickets")? {
        Some(raw) => serde_json::from_str(&raw).map_err(|e| corrupt(&e))?,
        None => Vec::new(),
    };
    Ok(TicketProposal {
        id: ProposalId::new(text(row, "id")?),
        conversation: ConversationId::new(text(row, "conversation")?),
        ticket,
        children,
        status: ProposalStatus::parse(&text(row, "status")?).map_err(|e| corrupt(&e))?,
        tickets: tickets.into_iter().map(TicketId::new).collect(),
        created_at: int(row, "created_at")?,
        decided_at: opt_int(row, "decided_at")?,
    })
}

pub(crate) async fn add_in(
    conn: &mut SqliteConnection,
    proposal: &TicketProposal,
) -> Result<(), WorkError> {
    let mut select = Query::select();
    select
        .column(WorkConversations::Status)
        .from(WorkConversations::Table)
        .and_where(Expr::col(WorkConversations::Id).eq(proposal.conversation.as_str()));
    let rows = fetch(conn, &select).await?;
    let Some(row) = rows.first() else {
        return Err(not_found("conversation", proposal.conversation.as_str()));
    };
    if ConversationStatus::parse(&text(row, "status")?).map_err(|e| corrupt(&e))?
        == ConversationStatus::Closed
    {
        return Err(WorkError::Conflict("the conversation is closed".to_owned()));
    }
    if get_in(conn, &proposal.id).await?.is_some() {
        return Err(WorkError::Conflict(
            "the proposal already exists".to_owned(),
        ));
    }
    let pending = of_in(conn, &proposal.conversation)
        .await?
        .iter()
        .filter(|p| p.status == ProposalStatus::Pending)
        .count();
    if pending >= MAX_PENDING_PROPOSALS {
        return Err(WorkError::Conflict(
            "the conversation has too many proposals waiting for a person".to_owned(),
        ));
    }
    let children: Vec<ProposedChildDto> = proposal
        .children
        .iter()
        .map(|c| ProposedChildDto {
            project: c.project.clone(),
            title: c.ticket.title.clone(),
            description: c.ticket.description.clone(),
            acceptance_criteria: c.ticket.acceptance_criteria.clone(),
        })
        .collect();
    let mut insert = Query::insert();
    insert
        .into_table(WorkTicketProposals::Table)
        .columns(COLUMNS)
        .values_panic([
            proposal.id.as_str().into(),
            proposal.conversation.as_str().into(),
            proposal.status.as_str().into(),
            proposal.ticket.title.as_str().into(),
            proposal.ticket.description.as_str().into(),
            serde_json::to_string(&proposal.ticket.acceptance_criteria)
                .map_err(|e| corrupt(&e))?
                .into(),
            serde_json::to_string(&children)
                .map_err(|e| corrupt(&e))?
                .into(),
            Option::<String>::None.into(),
            proposal.created_at.into(),
            Option::<i64>::None.into(),
        ]);
    exec(conn, &insert).await?;
    Ok(())
}

pub(crate) async fn get_in(
    conn: &mut SqliteConnection,
    id: &ProposalId,
) -> Result<Option<TicketProposal>, WorkError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(WorkTicketProposals::Table)
        .and_where(Expr::col(WorkTicketProposals::Id).eq(id.as_str()));
    fetch(conn, &select)
        .await?
        .first()
        .map(proposal_from)
        .transpose()
}

pub(crate) async fn of_in(
    conn: &mut SqliteConnection,
    conversation: &ConversationId,
) -> Result<Vec<TicketProposal>, WorkError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(WorkTicketProposals::Table)
        .and_where(Expr::col(WorkTicketProposals::Conversation).eq(conversation.as_str()))
        .order_by(WorkTicketProposals::CreatedAt, Order::Asc)
        .order_by(WorkTicketProposals::Id, Order::Asc);
    fetch(conn, &select)
        .await?
        .iter()
        .map(proposal_from)
        .collect()
}

/// Applies a person's decision to a pending proposal: a proposal that is gone is not found, one
/// that was decided is a conflict (and the whole step rolls back).
pub(crate) async fn decide_in(
    conn: &mut SqliteConnection,
    decision: &ProposalDecision,
) -> Result<(), WorkError> {
    let tickets: Vec<&str> = decision.tickets.iter().map(TicketId::as_str).collect();
    let mut update = Query::update();
    update
        .table(WorkTicketProposals::Table)
        .value(WorkTicketProposals::Status, decision.status.as_str())
        .value(
            WorkTicketProposals::Tickets,
            serde_json::to_string(&tickets).map_err(|e| corrupt(&e))?,
        )
        .value(WorkTicketProposals::DecidedAt, decision.at)
        .and_where(Expr::col(WorkTicketProposals::Id).eq(decision.id.as_str()))
        .and_where(Expr::col(WorkTicketProposals::Status).eq(ProposalStatus::Pending.as_str()));
    if exec(conn, &update).await? == 0 {
        if get_in(conn, &decision.id).await?.is_none() {
            return Err(not_found("proposal", decision.id.as_str()));
        }
        return Err(WorkError::Conflict(
            "the proposal was already decided".to_owned(),
        ));
    }
    Ok(())
}
