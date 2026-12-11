//! The port `fogond` uses to reach the orchestrator (D124): the use cases of the control plane
//! that the app needs, and its stream of domain events. The same port has an in-process adapter
//! (local mode: the control plane lives in the daemon's process) and an HTTP one (remote mode: a
//! deployed orchestrator), so nothing above it knows which one it talks to.

use async_trait::async_trait;

use crate::work::application::{
    CreateTicket, DomainEvent, PostMessage, Posted, TicketFilter, WorkError,
};
use crate::work::domain::{
    Message, Project, Run, RunEvent, RunId, Ticket, TicketKey, TicketStatus,
};

/// What the orchestrator tells an open stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEvent {
    /// A domain event, with its stream id when the adapter has one (resume point).
    Domain {
        /// `<epoch>-<seq>` for a remote stream; `None` in process.
        id: Option<String>,
        /// What happened.
        event: DomainEvent,
    },
    /// The stream lost its thread (a lagging reader or a resume point that is gone): read the
    /// state again.
    Resync,
}

/// An open stream of events.
#[async_trait]
pub trait ControlEvents: Send {
    /// The next event, waiting for it; `None` when the stream ended for good.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when a remote connection breaks: reopen with the last id.
    async fn next(&mut self) -> Result<Option<ControlEvent>, WorkError>;
}

/// The control plane as `fogond` sees it.
#[async_trait]
pub trait ControlApi: Send + Sync {
    /// The projects the orchestrator knows.
    async fn projects(&self) -> Result<Vec<Project>, WorkError>;

    /// Creates or updates a project.
    async fn apply_project(&self, project: Project) -> Result<(), WorkError>;

    /// A new ticket, sent to work or kept in the backlog.
    async fn create_ticket(&self, create: CreateTicket) -> Result<Posted, WorkError>;

    /// A human message: starts a ticket or continues one, and queues a run.
    async fn post_message(&self, post: PostMessage) -> Result<Posted, WorkError>;

    /// Tickets, newest first.
    async fn tickets(&self, filter: &TicketFilter, limit: u32) -> Result<Vec<Ticket>, WorkError>;

    /// One ticket.
    async fn ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError>;

    /// Moves a ticket to a state its machine allows.
    async fn move_ticket(&self, key: &TicketKey, to: TicketStatus) -> Result<Ticket, WorkError>;

    /// Cancels the ticket and its runs.
    async fn cancel_ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError>;

    /// The thread of a ticket after message `after`, at most `limit`.
    async fn thread(
        &self,
        key: &TicketKey,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError>;

    /// The runs of a ticket, oldest first.
    async fn runs(&self, key: &TicketKey) -> Result<Vec<Run>, WorkError>;

    /// The events of a run after sequence `after`, at most `limit`.
    async fn run_events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError>;

    /// Opens the event stream, resuming after `last_event_id` when the adapter can.
    async fn events(
        &self,
        last_event_id: Option<&str>,
    ) -> Result<Box<dyn ControlEvents>, WorkError>;
}
