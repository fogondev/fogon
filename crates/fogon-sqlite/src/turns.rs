//! The turns of conversations on the state database (migration 31, S9, T5.2). A turn is a
//! [`Run`] of a conversation: its row has the columns of `work_runs` (read through the same
//! mapping) and names the conversation instead of a ticket. [`SqliteWorkStore`](crate::SqliteWorkStore)
//! delegates its turn methods here; each write is one `BEGIN IMMEDIATE` transaction.

use fogon_core::work::application::WorkError;
use fogon_core::work::domain::{
    ClaimGrant, ClaimRequest, ConversationId, Run, RunId, RunStatus, WorkspaceName,
};
use sea_query::{Alias, Expr, ExprTrait, Order, Query};
use sqlx::SqliteConnection;

use crate::schema::{WorkConversationMessages, WorkConversations, WorkProjects, WorkRuns};
use crate::work::{
    RUN_COLUMNS, corrupt, db_u64, exec, exists, fetch, not_found, opt_text, run_from, run_values,
};

const TABLE: &str = "work_conversation_turns";

#[allow(clippy::needless_pass_by_value)] // the call sites pass the iden by value
fn alias(column: impl sea_query::Iden) -> Alias {
    Alias::new(column.to_string())
}

/// The select of turns: the columns of a run, with the conversation standing as its `ticket`.
fn select_turns() -> sea_query::SelectStatement {
    let mut select = Query::select();
    for column in RUN_COLUMNS
        .into_iter()
        .filter(|c| !matches!(c, WorkRuns::Ticket))
    {
        select.column(alias(column));
    }
    select
        .column(Alias::new("conversation"))
        .expr_as(Expr::col(Alias::new("conversation")), Alias::new("ticket"))
        .from(Alias::new(TABLE));
    select
}

async fn turns_where(
    conn: &mut SqliteConnection,
    filter: impl FnOnce(&mut sea_query::SelectStatement),
) -> Result<Vec<Run>, WorkError> {
    let mut select = select_turns();
    filter(&mut select);
    select
        .order_by(Alias::new("queued_at"), Order::Asc)
        .order_by(Alias::new("id"), Order::Asc);
    fetch(conn, &select).await?.iter().map(run_from).collect()
}

pub(crate) async fn get_in(
    conn: &mut SqliteConnection,
    id: &RunId,
) -> Result<Option<Run>, WorkError> {
    Ok(turns_where(conn, |s| {
        s.and_where(Expr::col(Alias::new("id")).eq(id.as_str()));
    })
    .await?
    .into_iter()
    .next())
}

pub(crate) async fn of_conversation(
    conn: &mut SqliteConnection,
    conversation: &ConversationId,
) -> Result<Vec<Run>, WorkError> {
    turns_where(conn, |s| {
        s.and_where(Expr::col(Alias::new("conversation")).eq(conversation.as_str()));
    })
    .await
}

pub(crate) async fn in_states(
    conn: &mut SqliteConnection,
    statuses: &[RunStatus],
) -> Result<Vec<Run>, WorkError> {
    turns_where(conn, |s| {
        s.and_where(Expr::col(Alias::new("status")).is_in(statuses.iter().map(|x| x.as_str())));
    })
    .await
}

/// Inserts the turn unless its conversation has one active, in the transaction `conn` is in.
pub(crate) async fn queue_in(conn: &mut SqliteConnection, turn: &Run) -> Result<bool, WorkError> {
    let Some(conversation) = &turn.conversation else {
        return Err(WorkError::Conflict(
            "a turn names its conversation".to_owned(),
        ));
    };
    if !exists(
        conn,
        WorkConversations::Table,
        WorkConversations::Id,
        conversation.as_str(),
    )
    .await?
    {
        return Err(not_found("conversation", conversation.as_str()));
    }
    let active = turns_where(conn, |s| {
        s.and_where(Expr::col(Alias::new("conversation")).eq(conversation.as_str()))
            .and_where(Expr::col(Alias::new("status")).is_in([
                RunStatus::Queued.as_str(),
                RunStatus::Claimed.as_str(),
                RunStatus::Running.as_str(),
            ]));
    })
    .await?;
    if !active.is_empty() {
        return Ok(false);
    }
    if get_in(conn, &turn.id).await?.is_some() {
        return Err(WorkError::Conflict("the turn already exists".to_owned()));
    }
    let mut columns = vec![
        Alias::new("id"),
        Alias::new("conversation"),
        Alias::new("project"),
        alias(WorkRuns::RequiredProvider),
        alias(WorkRuns::RequiredRuntime),
        alias(WorkRuns::RequiredLabel),
        alias(WorkRuns::RetryLost),
        alias(WorkRuns::MaxMinutes),
        alias(WorkRuns::QueuedAt),
        alias(WorkRuns::Rev),
    ];
    let mut values: Vec<Expr> = vec![
        turn.id.as_str().into(),
        conversation.as_str().into(),
        turn.project.as_str().into(),
        turn.requirements.provider.as_str().into(),
        turn.requirements.runtime.clone().into(),
        turn.requirements.label.clone().into(),
        i64::from(turn.retry_lost).into(),
        i64::from(turn.max_minutes).into(),
        turn.queued_at.into(),
        0_i64.into(),
    ];
    for (column, value) in run_values(turn) {
        columns.push(alias(column));
        values.push(value);
    }
    let mut insert = Query::insert();
    insert
        .into_table(Alias::new(TABLE))
        .columns(columns)
        .values_panic(values);
    exec(conn, &insert).await?;
    Ok(true)
}

pub(crate) async fn commit_in(conn: &mut SqliteConnection, turn: &Run) -> Result<(), WorkError> {
    let mut update = Query::update();
    update
        .table(Alias::new(TABLE))
        .values(run_values(turn).into_iter().map(|(c, v)| (alias(c), v)))
        .value(Alias::new("rev"), Expr::col(Alias::new("rev")).add(1))
        .and_where(Expr::col(Alias::new("id")).eq(turn.id.as_str()))
        .and_where(Expr::col(Alias::new("rev")).eq(db_u64(turn.rev)));
    if exec(conn, &update).await? == 1 {
        return Ok(());
    }
    if get_in(conn, &turn.id).await?.is_some() {
        return Err(WorkError::Conflict(
            "the turn changed since it was read".to_owned(),
        ));
    }
    Err(not_found("turn", turn.id.as_str()))
}

pub(crate) async fn claim_in(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    request: &ClaimRequest,
    now: i64,
    lease_ttl_ms: i64,
) -> Result<Option<Run>, WorkError> {
    if request.free_slots == 0 {
        return Ok(None);
    }
    let mut projects = Query::select();
    projects
        .column(WorkProjects::Name)
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Workspace).eq(workspace.as_str()));
    let inside: std::collections::HashSet<String> = fetch(conn, &projects)
        .await?
        .iter()
        .map(|row| crate::work::text(row, "name"))
        .collect::<Result<_, _>>()?;
    let queued = in_states(conn, &[RunStatus::Queued]).await?;
    let Some(mut turn) = queued.into_iter().find(|t| {
        inside.contains(&t.project)
            && request.providers.contains(&t.requirements.provider)
            && t.requirements
                .runtime
                .as_ref()
                .is_none_or(|name| *name == request.runtime)
            && t.requirements
                .label
                .as_ref()
                .is_none_or(|label| request.labels.contains(label))
    }) else {
        return Ok(None);
    };
    let conversation = turn
        .conversation
        .clone()
        .ok_or_else(|| corrupt(&"a stored turn names no conversation"))?;
    let mut last = Query::select();
    last.expr_as(
        Expr::col(WorkConversationMessages::Seq).max(),
        Alias::new("last"),
    )
    .from(WorkConversationMessages::Table)
    .and_where(Expr::col(WorkConversationMessages::Conversation).eq(conversation.as_str()));
    let thread = fetch(conn, &last)
        .await?
        .first()
        .map(|row| crate::work::opt_int(row, "last"))
        .transpose()?
        .flatten()
        .unwrap_or(0);
    let mut session = Query::select();
    session
        .column(WorkConversations::ProviderSession)
        .from(WorkConversations::Table)
        .and_where(Expr::col(WorkConversations::Id).eq(conversation.as_str()));
    let session_in = match fetch(conn, &session).await?.first() {
        Some(row) => opt_text(row, "provider_session")?,
        None => None,
    };
    turn.claim(
        ClaimGrant {
            runtime: request.runtime.clone(),
            messages_to: u32::try_from(thread).map_err(|e| corrupt(&e))?,
            session_in,
        },
        now,
        lease_ttl_ms,
    )?;
    commit_in(conn, &turn).await?;
    turn.rev += 1;
    Ok(Some(turn))
}
