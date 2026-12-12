//! Workspace tickets (S5, D142, T7.1): the inbox, epics and planning of a workspace, with their own
//! `ACME-N` key. A project ticket (`CHK-N`) is code work that ends in a PR; a workspace ticket is
//! read and planned by agents and never has a code run. Two levels only: a workspace ticket is the
//! parent, project tickets are its children, and its state is derived from theirs.
//!
//! A workspace ticket has no run, no thread and no agent session: it lives in its own table, so
//! nothing that queues or claims work can reach it, and a request to work on one is refused (T7.3
//! gives workspace agents a read-only sandbox; until then no code run starts from one).

use super::{ControlPlane, WorkError};
use crate::work::application::ports::{Changes, DomainEvent, NewWorkspaceTicket};
use crate::work::domain::{
    DomainError, KeyPrefix, Origin, Project, Ticket, TicketDraft, TicketId, TicketKey,
    TicketStatus, Workspace, WorkspaceName, WorkspaceTicket, derive_parent_status,
};

/// A workspace ticket to create (CLI, API).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateWorkspaceTicket {
    /// The title (its first line).
    pub title: String,
    /// The description.
    pub description: String,
    /// Where it comes from.
    pub origin: Origin,
}

/// A workspace ticket with its children and the state that counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceTicketView {
    /// The ticket as stored.
    pub ticket: WorkspaceTicket,
    /// Its state: derived from the children when it has any, else the stored one.
    pub status: TicketStatus,
    /// Its children, oldest first.
    pub children: Vec<Ticket>,
}

/// The most tickets of a workspace one list reads before it filters by state.
const LIST_CAP: u32 = 500;

fn not_found(key: &TicketKey) -> WorkError {
    WorkError::NotFound {
        kind: "ticket",
        id: key.to_string(),
    }
}

impl ControlPlane {
    /// Sets (or clears, with `None`) the prefix of a workspace's own tickets.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown workspace; [`WorkError::Conflict`] when another
    /// workspace or a project has the prefix, or when the workspace has tickets and the prefix
    /// would change.
    pub async fn set_workspace_key_prefix(
        &self,
        name: &WorkspaceName,
        prefix: Option<KeyPrefix>,
    ) -> Result<Workspace, WorkError> {
        self.store
            .set_workspace_key_prefix(name, prefix.as_ref())
            .await?;
        self.store
            .workspace(name)
            .await?
            .ok_or_else(|| WorkError::NotFound {
                kind: "workspace",
                id: crate::shared::domain::quote(name.as_str()),
            })
    }

    /// Creates a workspace ticket: it waits in the backlog and takes the next number of the
    /// workspace's own counter.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown workspace; [`WorkError::Conflict`] when the
    /// workspace has no key prefix yet.
    pub async fn create_workspace_ticket(
        &self,
        workspace: &WorkspaceName,
        create: CreateWorkspaceTicket,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let now = self.clock.now_ms();
        let mut changes = Changes::default();
        changes.new_workspace_tickets.push(NewWorkspaceTicket {
            id: TicketId::new(self.ids.next_id()),
            workspace: workspace.clone(),
            draft: TicketDraft {
                title: create.title,
                description: create.description,
                origin: create.origin,
                status: TicketStatus::Backlog,
            },
            conversation: None,
            creation: None,
            created_at: now,
        });
        let made = self
            .store
            .commit(changes)
            .await?
            .workspace_tickets
            .into_iter()
            .next()
            .ok_or_else(|| WorkError::Corrupt("the store did not return the ticket".to_owned()))?;
        self.bus.publish(DomainEvent::TicketCreated {
            ticket: made.key.clone(),
        });
        self.view_of_workspace_ticket(made).await
    }

    /// A workspace ticket of `workspace` by key; one of another workspace, or a project ticket,
    /// answers as if it did not exist.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn workspace_ticket_in(
        &self,
        workspace: &WorkspaceName,
        key: &TicketKey,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let ticket = self.required_workspace_ticket(workspace, key).await?;
        self.view_of_workspace_ticket(ticket).await
    }

    /// The workspace tickets of `workspace`, newest first, optionally only those whose state (the
    /// derived one for a parent) is `status`.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspace_tickets_in(
        &self,
        workspace: &WorkspaceName,
        status: Option<TicketStatus>,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicketView>, WorkError> {
        let read = if status.is_some() { LIST_CAP } else { limit };
        let mut views = Vec::new();
        for ticket in self.store.workspace_tickets(workspace, read).await? {
            let view = self.view_of_workspace_ticket(ticket).await?;
            if status.is_none_or(|wanted| view.status == wanted) {
                views.push(view);
            }
        }
        views.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(views)
    }

    /// A person moves a workspace ticket along the table. A parent with children takes no manual
    /// move (its state is theirs), and `todo` is refused: it would queue a code run, which a
    /// workspace ticket never has.
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Conflict`] for a parent with children or `todo`;
    /// [`WorkError::Domain`] for a move the table does not declare.
    pub async fn move_workspace_ticket(
        &self,
        workspace: &WorkspaceName,
        key: &TicketKey,
        to: TicketStatus,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let mut ticket = self.required_workspace_ticket(workspace, key).await?;
        if !self.store.children_of(key).await?.is_empty() {
            return Err(WorkError::Conflict(format!(
                "{key} has children: its state comes from them and cannot be set by hand"
            )));
        }
        if to == TicketStatus::Todo {
            return Err(WorkError::Conflict(format!(
                "{key} is a workspace ticket: it gets no code run (workspace agents get a \
                 read-only sandbox in T7.3), so it cannot be sent to work"
            )));
        }
        let from = ticket.status;
        ticket.transition(to, self.clock.now_ms())?;
        self.store
            .commit(Changes {
                workspace_tickets: vec![ticket.clone()],
                ..Changes::default()
            })
            .await?;
        self.bus.publish(DomainEvent::TicketStatusChanged {
            ticket: key.clone(),
            from,
            to,
        });
        let moved = self.required_workspace_ticket(workspace, key).await?;
        self.view_of_workspace_ticket(moved).await
    }

    async fn required_workspace_ticket(
        &self,
        workspace: &WorkspaceName,
        key: &TicketKey,
    ) -> Result<WorkspaceTicket, WorkError> {
        match self.store.workspace_ticket_by_key(key).await? {
            Some(ticket) if ticket.workspace == *workspace => Ok(ticket),
            _ => Err(not_found(key)),
        }
    }

    /// The parent a new child of `project` names: a workspace ticket of the project's workspace.
    pub(super) async fn parent_for(
        &self,
        project: &Project,
        key: &TicketKey,
    ) -> Result<WorkspaceTicket, WorkError> {
        if self.store.ticket_by_key(key).await?.is_some() {
            return Err(DomainError::Invalid(format!(
                "{key} is a project ticket: a parent is a workspace ticket, and a child of a \
                 child is not allowed (two levels only)"
            ))
            .into());
        }
        let parent = self
            .required_workspace_ticket(&project.workspace, key)
            .await?;
        if parent.status == TicketStatus::Cancelled && self.store.children_of(key).await?.is_empty()
        {
            return Err(
                DomainError::Invalid(format!("{key} was cancelled: it takes no children")).into(),
            );
        }
        Ok(parent)
    }

    pub(super) async fn view_of_workspace_ticket(
        &self,
        ticket: WorkspaceTicket,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let children = self.store.children_of(&ticket.key).await?;
        let statuses: Vec<TicketStatus> = children.iter().map(|c| c.status).collect();
        let status = derive_parent_status(&statuses).unwrap_or(ticket.status);
        Ok(WorkspaceTicketView {
            ticket,
            status,
            children,
        })
    }
}
