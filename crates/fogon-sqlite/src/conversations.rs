//! Conversations on the state database (migration 30, S9): their rows and their threads, with
//! every statement built by `sea-query`. [`SqliteWorkStore`](crate::SqliteWorkStore) delegates its
//! conversation methods here; each write is one `BEGIN IMMEDIATE` transaction.

use fogon_core::work::application::{ConversationFilter, WorkError};
use fogon_core::work::domain::{
    AgentName, Author, Conversation, ConversationId, ConversationMessage, ConversationStatus,
    NewConversationMessage, WorkspaceName,
};
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteRow;

use crate::schema::{
    WorkAgents, WorkConversationMessages, WorkConversations, WorkProjects, Workspaces,
};
use crate::work::{corrupt, exec, fetch, int, not_found, opt_int, opt_text, small, text};

const COLUMNS: [WorkConversations; 10] = [
    WorkConversations::Id,
    WorkConversations::Workspace,
    WorkConversations::Agent,
    WorkConversations::Project,
    WorkConversations::Title,
    WorkConversations::ProviderSession,
    WorkConversations::Status,
    WorkConversations::CreatedAt,
    WorkConversations::UpdatedAt,
    WorkConversations::AgentDeleted,
];

const MESSAGE_COLUMNS: [WorkConversationMessages; 5] = [
    WorkConversationMessages::Conversation,
    WorkConversationMessages::Seq,
    WorkConversationMessages::Author,
    WorkConversationMessages::Text,
    WorkConversationMessages::At,
];

fn conversation_from(row: &SqliteRow) -> Result<Conversation, WorkError> {
    Ok(Conversation {
        id: ConversationId::new(text(row, "id")?),
        workspace: WorkspaceName::new(&text(row, "workspace")?).map_err(|e| corrupt(&e))?,
        agent: AgentName::new(&text(row, "agent")?).map_err(|e| corrupt(&e))?,
        project: opt_text(row, "project")?,
        title: text(row, "title")?,
        provider_session: opt_text(row, "provider_session")?,
        status: ConversationStatus::parse(&text(row, "status")?).map_err(|e| corrupt(&e))?,
        agent_deleted: opt_int(row, "agent_deleted")?.unwrap_or(0) != 0,
        created_at: int(row, "created_at")?,
        updated_at: int(row, "updated_at")?,
        spent_tokens: 0,
        budget_tokens: fogon_core::work::domain::DEFAULT_TALK_BUDGET_TOKENS,
    })
}

fn message_from(row: &SqliteRow) -> Result<ConversationMessage, WorkError> {
    Ok(ConversationMessage {
        conversation: ConversationId::new(text(row, "conversation")?),
        seq: small(row, "seq")?,
        author: Author::parse(&text(row, "author")?).map_err(|e| corrupt(&e))?,
        text: text(row, "text")?,
        at: int(row, "at")?,
    })
}

async fn exists(
    conn: &mut SqliteConnection,
    select: sea_query::SelectStatement,
) -> Result<bool, WorkError> {
    Ok(!fetch(conn, &select).await?.is_empty())
}

pub(crate) async fn open_in(
    conn: &mut SqliteConnection,
    conversation: &Conversation,
) -> Result<(), WorkError> {
    let workspace = conversation.workspace.as_str();
    let mut select = Query::select();
    select
        .expr(Expr::val(1))
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::Name).eq(workspace));
    if !exists(conn, select).await? {
        return Err(not_found("workspace", workspace));
    }
    let mut select = Query::select();
    select
        .expr(Expr::val(1))
        .from(WorkAgents::Table)
        .and_where(Expr::col(WorkAgents::Workspace).eq(workspace))
        .and_where(Expr::col(WorkAgents::Name).eq(conversation.agent.as_str()));
    if !exists(conn, select).await? {
        return Err(not_found("agent", conversation.agent.as_str()));
    }
    if let Some(project) = &conversation.project {
        let mut select = Query::select();
        select
            .expr(Expr::val(1))
            .from(WorkProjects::Table)
            .and_where(Expr::col(WorkProjects::Name).eq(project.as_str()))
            .and_where(Expr::col(WorkProjects::Workspace).eq(workspace));
        if !exists(conn, select).await? {
            return Err(not_found("project", project));
        }
    }
    let mut select = Query::select();
    select
        .expr(Expr::val(1))
        .from(WorkConversations::Table)
        .and_where(Expr::col(WorkConversations::Id).eq(conversation.id.as_str()));
    if exists(conn, select).await? {
        return Err(WorkError::Conflict(
            "the conversation already exists".to_owned(),
        ));
    }
    let mut insert = Query::insert();
    insert
        .into_table(WorkConversations::Table)
        .columns(COLUMNS)
        .values_panic([
            conversation.id.as_str().into(),
            workspace.into(),
            conversation.agent.as_str().into(),
            conversation.project.clone().into(),
            conversation.title.as_str().into(),
            conversation.provider_session.clone().into(),
            conversation.status.as_str().into(),
            conversation.created_at.into(),
            conversation.updated_at.into(),
            i64::from(conversation.agent_deleted).into(),
        ]);
    exec(conn, &insert).await?;
    Ok(())
}

pub(crate) async fn get_in(
    conn: &mut SqliteConnection,
    id: &ConversationId,
) -> Result<Option<Conversation>, WorkError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(WorkConversations::Table)
        .and_where(Expr::col(WorkConversations::Id).eq(id.as_str()));
    fetch(conn, &select)
        .await?
        .first()
        .map(conversation_from)
        .transpose()
}

pub(crate) async fn list_in(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    filter: &ConversationFilter,
    limit: u32,
) -> Result<Vec<Conversation>, WorkError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(WorkConversations::Table)
        .and_where(Expr::col(WorkConversations::Workspace).eq(workspace.as_str()))
        .order_by(WorkConversations::UpdatedAt, Order::Desc)
        .order_by(WorkConversations::Id, Order::Asc)
        .limit(u64::from(limit));
    if let Some(agent) = &filter.agent {
        select.and_where(Expr::col(WorkConversations::Agent).eq(agent.as_str()));
    }
    if let Some(project) = &filter.project {
        select.and_where(Expr::col(WorkConversations::Project).eq(project.as_str()));
    }
    fetch(conn, &select)
        .await?
        .iter()
        .map(conversation_from)
        .collect()
}

/// The conversation, which must exist and be open.
async fn open_one(
    conn: &mut SqliteConnection,
    id: &ConversationId,
) -> Result<Conversation, WorkError> {
    let conversation = get_in(conn, id)
        .await?
        .ok_or_else(|| not_found("conversation", id.as_str()))?;
    if conversation.status == ConversationStatus::Closed {
        return Err(WorkError::Conflict("the conversation is closed".to_owned()));
    }
    Ok(conversation)
}

/// Moves `updated_at` forward only: a message stamped before the last change never rewinds it.
async fn touch(
    conn: &mut SqliteConnection,
    id: &ConversationId,
    now: i64,
) -> Result<(), WorkError> {
    let mut update = Query::update();
    update
        .table(WorkConversations::Table)
        .value(
            WorkConversations::UpdatedAt,
            Expr::cust_with_values("MAX(updated_at, ?)", [now]),
        )
        .and_where(Expr::col(WorkConversations::Id).eq(id.as_str()));
    exec(conn, &update).await?;
    Ok(())
}

pub(crate) async fn append_in(
    conn: &mut SqliteConnection,
    message: NewConversationMessage,
) -> Result<ConversationMessage, WorkError> {
    open_one(conn, &message.conversation).await?;
    let mut select = Query::select();
    select
        .expr_as(
            Expr::col(WorkConversationMessages::Seq).max(),
            sea_query::Alias::new("last"),
        )
        .from(WorkConversationMessages::Table)
        .and_where(
            Expr::col(WorkConversationMessages::Conversation).eq(message.conversation.as_str()),
        );
    let rows = fetch(conn, &select).await?;
    let last = rows
        .first()
        .map(|r| opt_int(r, "last"))
        .transpose()?
        .flatten()
        .unwrap_or(0);
    let seq = u32::try_from(last).map_err(|e| corrupt(&e))? + 1;
    let at = message.at;
    let stored = message.numbered(seq);
    let mut insert = Query::insert();
    insert
        .into_table(WorkConversationMessages::Table)
        .columns(MESSAGE_COLUMNS)
        .values_panic([
            stored.conversation.as_str().into(),
            i64::from(stored.seq).into(),
            stored.author.as_str().into(),
            stored.text.as_str().into(),
            stored.at.into(),
        ]);
    exec(conn, &insert).await?;
    touch(conn, &stored.conversation, at).await?;
    Ok(stored)
}

pub(crate) async fn messages_in(
    conn: &mut SqliteConnection,
    id: &ConversationId,
    after: u32,
    limit: u32,
) -> Result<Vec<ConversationMessage>, WorkError> {
    let mut select = Query::select();
    select
        .columns(MESSAGE_COLUMNS)
        .from(WorkConversationMessages::Table)
        .and_where(Expr::col(WorkConversationMessages::Conversation).eq(id.as_str()))
        .and_where(Expr::col(WorkConversationMessages::Seq).gt(i64::from(after)))
        .order_by(WorkConversationMessages::Seq, Order::Asc)
        .limit(u64::from(limit));
    fetch(conn, &select)
        .await?
        .iter()
        .map(message_from)
        .collect()
}

pub(crate) async fn set_session_in(
    conn: &mut SqliteConnection,
    id: &ConversationId,
    session: &str,
    now: i64,
) -> Result<Conversation, WorkError> {
    open_one(conn, id).await?;
    let mut update = Query::update();
    update
        .table(WorkConversations::Table)
        .value(WorkConversations::ProviderSession, session)
        .and_where(Expr::col(WorkConversations::Id).eq(id.as_str()));
    exec(conn, &update).await?;
    touch(conn, id, now).await?;
    get_in(conn, id)
        .await?
        .ok_or_else(|| not_found("conversation", id.as_str()))
}

pub(crate) async fn close_in(
    conn: &mut SqliteConnection,
    id: &ConversationId,
    now: i64,
) -> Result<Conversation, WorkError> {
    let conversation = get_in(conn, id)
        .await?
        .ok_or_else(|| not_found("conversation", id.as_str()))?;
    if conversation.status == ConversationStatus::Open {
        let mut update = Query::update();
        update
            .table(WorkConversations::Table)
            .value(
                WorkConversations::Status,
                ConversationStatus::Closed.as_str(),
            )
            .and_where(Expr::col(WorkConversations::Id).eq(id.as_str()));
        exec(conn, &update).await?;
        touch(conn, id, now).await?;
    }
    get_in(conn, id)
        .await?
        .ok_or_else(|| not_found("conversation", id.as_str()))
}

/// Closes the open conversations of an agent that was deleted and marks every conversation of it
/// that is not marked yet (D152). Returns the ids of the ones that were open.
pub(crate) async fn close_of_agent_in(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    agent: &AgentName,
    now: i64,
) -> Result<Vec<ConversationId>, WorkError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(WorkConversations::Table)
        .and_where(Expr::col(WorkConversations::Workspace).eq(workspace.as_str()))
        .and_where(Expr::col(WorkConversations::Agent).eq(agent.as_str()))
        .order_by(WorkConversations::Id, Order::Asc);
    let rows = fetch(conn, &select).await?;
    let mut closed = Vec::new();
    for conversation in rows.iter().map(conversation_from) {
        let conversation = conversation?;
        if conversation.agent_deleted {
            continue;
        }
        let was_open = conversation.status == ConversationStatus::Open;
        let mut update = Query::update();
        update
            .table(WorkConversations::Table)
            .value(WorkConversations::AgentDeleted, 1_i64)
            .and_where(Expr::col(WorkConversations::Id).eq(conversation.id.as_str()));
        if was_open {
            update.value(
                WorkConversations::Status,
                ConversationStatus::Closed.as_str(),
            );
        }
        exec(conn, &update).await?;
        if was_open {
            touch(conn, &conversation.id, now).await?;
            closed.push(conversation.id);
        }
    }
    Ok(closed)
}
