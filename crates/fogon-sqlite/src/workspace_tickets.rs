//! Workspace tickets on the state database (migration 39, S5, T7.1): the tickets of a workspace
//! itself, with their own `ACME-N` counter on `workspaces`, and the `parent` link of a project
//! ticket. [`SqliteWorkStore`](crate::SqliteWorkStore) delegates here. Nothing in this table is
//! reachable by a claim, a run or a thread: a workspace ticket has none.

use fogon_core::work::application::{NewWorkspaceTicket, ParentLink, WorkError};
use fogon_core::work::domain::{
    ConversationId, KeyPrefix, Origin, TicketId, TicketKey, WorkspaceName, WorkspaceTicket,
};
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteRow;

use crate::schema::{WorkProjects, WorkTickets, WorkWorkspaceTickets, Workspaces};
use crate::work::{corrupt, db_u64, exec, fetch, int, not_found, opt_text, small, text};

const COLUMNS: [WorkWorkspaceTickets; 15] = [
    WorkWorkspaceTickets::Id,
    WorkWorkspaceTickets::Workspace,
    WorkWorkspaceTickets::Number,
    WorkWorkspaceTickets::Key,
    WorkWorkspaceTickets::Title,
    WorkWorkspaceTickets::Description,
    WorkWorkspaceTickets::Status,
    WorkWorkspaceTickets::Origin,
    WorkWorkspaceTickets::Conversation,
    WorkWorkspaceTickets::CreatedAt,
    WorkWorkspaceTickets::UpdatedAt,
    WorkWorkspaceTickets::Rev,
    WorkWorkspaceTickets::CreatedBy,
    WorkWorkspaceTickets::CreatedByRun,
    WorkWorkspaceTickets::ChainDepth,
];

fn ticket_from(row: &SqliteRow) -> Result<WorkspaceTicket, WorkError> {
    Ok(WorkspaceTicket {
        id: TicketId::new(text(row, "id")?),
        workspace: WorkspaceName::new(&text(row, "workspace")?).map_err(|e| corrupt(&e))?,
        key: text(row, "key")?.parse().map_err(|e| corrupt(&e))?,
        title: text(row, "title")?,
        description: text(row, "description")?,
        status: text(row, "status")?.parse().map_err(|e| corrupt(&e))?,
        origin: Origin::parse(&text(row, "origin")?).map_err(|e| corrupt(&e))?,
        conversation: opt_text(row, "conversation")?.map(ConversationId::new),
        creation: crate::work::creation_from(row)?,
        created_at: int(row, "created_at")?,
        updated_at: int(row, "updated_at")?,
        rev: u64::try_from(int(row, "rev")?).map_err(|e| corrupt(&e))?,
    })
}

fn select() -> sea_query::SelectStatement {
    let mut select = Query::select();
    select.columns(COLUMNS).from(WorkWorkspaceTickets::Table);
    select
}

pub(crate) async fn by_id(
    conn: &mut SqliteConnection,
    id: &TicketId,
) -> Result<Option<WorkspaceTicket>, WorkError> {
    let mut query = select();
    query.and_where(Expr::col(WorkWorkspaceTickets::Id).eq(id.as_str()));
    fetch(conn, &query)
        .await?
        .first()
        .map(ticket_from)
        .transpose()
}

pub(crate) async fn by_key(
    conn: &mut SqliteConnection,
    key: &TicketKey,
) -> Result<Option<WorkspaceTicket>, WorkError> {
    let mut query = select();
    query.and_where(Expr::col(WorkWorkspaceTickets::Key).eq(key.to_string()));
    fetch(conn, &query)
        .await?
        .first()
        .map(ticket_from)
        .transpose()
}

pub(crate) async fn list(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    limit: u32,
) -> Result<Vec<WorkspaceTicket>, WorkError> {
    let mut query = select();
    query
        .and_where(Expr::col(WorkWorkspaceTickets::Workspace).eq(workspace.as_str()))
        .order_by(WorkWorkspaceTickets::CreatedAt, Order::Desc)
        .order_by(WorkWorkspaceTickets::Id, Order::Desc)
        .limit(u64::from(limit));
    fetch(conn, &query).await?.iter().map(ticket_from).collect()
}

/// Creates a workspace ticket with the next number of the workspace's counter; the counter is
/// bumped and read back in the same transaction, so no two tickets share a number.
pub(crate) async fn open(
    conn: &mut SqliteConnection,
    new: NewWorkspaceTicket,
) -> Result<WorkspaceTicket, WorkError> {
    let mut read = Query::select();
    read.columns([Workspaces::KeyPrefix])
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::Name).eq(new.workspace.as_str()));
    let rows = fetch(conn, &read).await?;
    let row = rows
        .first()
        .ok_or_else(|| not_found("workspace", new.workspace.as_str()))?;
    let Some(prefix) = opt_text(row, "key_prefix")? else {
        return Err(WorkError::Conflict(format!(
            "the workspace {} has no ticket key prefix: set one first",
            new.workspace
        )));
    };
    let mut bump = Query::update();
    bump.table(Workspaces::Table)
        .value(
            Workspaces::NextNumber,
            Expr::col(Workspaces::NextNumber).add(1),
        )
        .and_where(Expr::col(Workspaces::Name).eq(new.workspace.as_str()));
    exec(conn, &bump).await?;
    let mut counter = Query::select();
    counter
        .columns([Workspaces::NextNumber])
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::Name).eq(new.workspace.as_str()));
    let rows = fetch(conn, &counter).await?;
    let number = small(
        rows.first()
            .ok_or_else(|| not_found("workspace", new.workspace.as_str()))?,
        "next_number",
    )?;
    let key = TicketKey::new(KeyPrefix::new(&prefix).map_err(|e| corrupt(&e))?, number)
        .map_err(|e| corrupt(&e))?;
    let mut ticket = WorkspaceTicket::open(new.id, new.workspace, key, &new.draft, new.created_at);
    ticket.conversation = new.conversation;
    ticket.creation = new.creation;
    let mut insert = Query::insert();
    insert
        .into_table(WorkWorkspaceTickets::Table)
        .columns(COLUMNS)
        .values_panic([
            ticket.id.as_str().into(),
            ticket.workspace.as_str().into(),
            i64::from(number).into(),
            ticket.key.to_string().into(),
            ticket.title.as_str().into(),
            ticket.description.as_str().into(),
            ticket.status.as_str().into(),
            ticket.origin.as_str().into(),
            ticket
                .conversation
                .as_ref()
                .map(ConversationId::to_string)
                .into(),
            ticket.created_at.into(),
            ticket.updated_at.into(),
            0_i64.into(),
            ticket.creation.as_ref().map(|c| c.agent.to_string()).into(),
            ticket.creation.as_ref().map(|c| c.run.to_string()).into(),
            ticket.creation.as_ref().map(|c| i64::from(c.depth)).into(),
        ]);
    exec(conn, &insert).await?;
    Ok(ticket)
}

/// Writes a changed workspace ticket if nobody changed it since it was read.
pub(crate) async fn update(
    conn: &mut SqliteConnection,
    ticket: &WorkspaceTicket,
) -> Result<(), WorkError> {
    let mut update = Query::update();
    update
        .table(WorkWorkspaceTickets::Table)
        .value(WorkWorkspaceTickets::Title, ticket.title.as_str())
        .value(
            WorkWorkspaceTickets::Description,
            ticket.description.as_str(),
        )
        .value(WorkWorkspaceTickets::Status, ticket.status.as_str())
        .value(WorkWorkspaceTickets::UpdatedAt, ticket.updated_at)
        .value(
            WorkWorkspaceTickets::Rev,
            Expr::col(WorkWorkspaceTickets::Rev).add(1),
        )
        .and_where(Expr::col(WorkWorkspaceTickets::Id).eq(ticket.id.as_str()))
        .and_where(Expr::col(WorkWorkspaceTickets::Rev).eq(db_u64(ticket.rev)));
    if exec(conn, &update).await? == 1 {
        return Ok(());
    }
    if by_id(conn, &ticket.id).await?.is_some() {
        return Err(WorkError::Conflict(
            "the ticket changed since it was read".to_owned(),
        ));
    }
    Err(not_found("ticket", ticket.id.as_str()))
}

/// Links a project ticket to its workspace parent. Refused: a child that is not a project ticket,
/// a parent that is not a workspace ticket of the child's workspace (answered as not found), and
/// a ticket that already has a parent.
pub(crate) async fn link(conn: &mut SqliteConnection, link: &ParentLink) -> Result<(), WorkError> {
    let parent = by_id(conn, &link.parent)
        .await?
        .ok_or_else(|| not_found("ticket", link.parent.as_str()))?;
    let mut child = Query::select();
    child
        .columns([WorkTickets::Parent, WorkTickets::Project])
        .from(WorkTickets::Table)
        .and_where(Expr::col(WorkTickets::Id).eq(link.child.as_str()));
    let rows = fetch(conn, &child).await?;
    let row = rows
        .first()
        .ok_or_else(|| not_found("ticket", link.child.as_str()))?;
    let mut project = Query::select();
    project
        .columns([WorkProjects::Workspace])
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Name).eq(text(row, "project")?));
    let workspace = fetch(conn, &project).await?;
    let same = match workspace.first() {
        Some(found) => text(found, "workspace")? == parent.workspace.as_str(),
        None => false,
    };
    if !same {
        return Err(not_found("ticket", &parent.key.to_string()));
    }
    if opt_text(row, "parent")?.is_some() {
        return Err(WorkError::Conflict(
            "the ticket already has a parent".to_owned(),
        ));
    }
    let mut set = Query::update();
    set.table(WorkTickets::Table)
        .value(WorkTickets::Parent, parent.key.to_string())
        .and_where(Expr::col(WorkTickets::Id).eq(link.child.as_str()));
    exec(conn, &set).await?;
    Ok(())
}

/// Sets or clears a workspace's ticket prefix (see [`WorkStore::set_workspace_key_prefix`]).
///
/// [`WorkStore::set_workspace_key_prefix`]: fogon_core::work::application::WorkStore::set_workspace_key_prefix
pub(crate) async fn set_prefix(
    conn: &mut SqliteConnection,
    name: &WorkspaceName,
    prefix: Option<&KeyPrefix>,
) -> Result<(), WorkError> {
    let mut read = Query::select();
    read.columns([Workspaces::KeyPrefix])
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::Name).eq(name.as_str()));
    let rows = fetch(conn, &read).await?;
    let current = rows
        .first()
        .ok_or_else(|| not_found("workspace", name.as_str()))?;
    let current = opt_text(current, "key_prefix")?;
    if current.as_deref() == prefix.map(KeyPrefix::as_str) {
        return Ok(());
    }
    if let Some(prefix) = prefix {
        let mut projects = Query::select();
        projects
            .column(WorkProjects::Name)
            .from(WorkProjects::Table)
            .and_where(Expr::col(WorkProjects::KeyPrefix).eq(prefix.as_str()));
        let mut others = Query::select();
        others
            .column(Workspaces::Name)
            .from(Workspaces::Table)
            .and_where(Expr::col(Workspaces::KeyPrefix).eq(prefix.as_str()))
            .and_where(Expr::col(Workspaces::Name).ne(name.as_str()));
        if !fetch(conn, &projects).await?.is_empty() || !fetch(conn, &others).await?.is_empty() {
            return Err(WorkError::Conflict(
                "another workspace or a project has this key prefix".to_owned(),
            ));
        }
    }
    let mut tickets = Query::select();
    tickets
        .column(WorkWorkspaceTickets::Id)
        .from(WorkWorkspaceTickets::Table)
        .and_where(Expr::col(WorkWorkspaceTickets::Workspace).eq(name.as_str()))
        .limit(1);
    if !fetch(conn, &tickets).await?.is_empty() {
        return Err(WorkError::Conflict(
            "the key prefix of a workspace with tickets cannot change".to_owned(),
        ));
    }
    let mut set = Query::update();
    set.table(Workspaces::Table)
        .value(Workspaces::KeyPrefix, prefix.map(|p| p.as_str().to_owned()))
        .and_where(Expr::col(Workspaces::Name).eq(name.as_str()));
    exec(conn, &set).await?;
    Ok(())
}
