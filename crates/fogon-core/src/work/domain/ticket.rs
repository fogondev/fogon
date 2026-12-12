use std::str::FromStr;

use super::agent::AgentName;
use super::error::DomainError;
use super::ids::{ConversationId, RunId, TicketId};
use super::key::TicketKey;
use super::workspace::WorkspaceName;

/// The longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;

/// The seven fixed states of a ticket (D105, D126).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TicketStatus {
    /// Created, not sent to work.
    Backlog,
    /// Waiting for a runtime to claim its run.
    Todo,
    /// A runtime holds its run.
    InProgress,
    /// The agent delivered and a person must look.
    InReview,
    /// Finished.
    Done,
    /// Waiting on a person, or a run failed or was lost.
    Blocked,
    /// Dropped; final.
    Cancelled,
}

impl TicketStatus {
    /// Every state, in board order.
    pub const ALL: [Self; 7] = [
        Self::Backlog,
        Self::Todo,
        Self::InProgress,
        Self::InReview,
        Self::Done,
        Self::Blocked,
        Self::Cancelled,
    ];

    /// The name stored and shown.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Todo => "todo",
            Self::InProgress => "in_progress",
            Self::InReview => "in_review",
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
        }
    }

    /// The transition table of the design: whether a ticket may go from `self` to `to`.
    #[must_use]
    pub fn can_become(self, to: Self) -> bool {
        use TicketStatus::{Backlog, Blocked, Cancelled, Done, InProgress, InReview, Todo};
        match (self, to) {
            (Backlog | InReview | Blocked | Done, Todo)
            | (Todo, InProgress)
            | (InProgress, InReview | Done | Blocked)
            | (InReview, Done) => true,
            (Done | Cancelled, Cancelled) => false,
            (_, Cancelled) => self != Cancelled,
            _ => false,
        }
    }
}

impl FromStr for TicketStatus {
    type Err = DomainError;

    fn from_str(name: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == name)
            .ok_or_else(|| DomainError::Unknown {
                kind: "ticket status",
                name: crate::shared::domain::quote(name),
            })
    }
}

/// Where a ticket was created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A first chat message.
    Chat,
    /// `fogon ticket`.
    Cli,
    /// The HTTP API.
    Api,
    /// A proposal a person confirmed in a conversation (S9, T5.4).
    Conversation,
    /// An agent created it from a run, through `fogon-mcp` (S13, T7.2, D160).
    Agent,
    /// A trigger woke the agent: a signed webhook or a poll of the source (S13, T8.1).
    Trigger,
}

impl Origin {
    /// The name stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Cli => "cli",
            Self::Api => "api",
            Self::Conversation => "conversation",
            Self::Agent => "agent",
            Self::Trigger => "trigger",
        }
    }

    /// Reads a stored name.
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for any other name.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        match name {
            "chat" => Ok(Self::Chat),
            "cli" => Ok(Self::Cli),
            "api" => Ok(Self::Api),
            "conversation" => Ok(Self::Conversation),
            "agent" => Ok(Self::Agent),
            "trigger" => Ok(Self::Trigger),
            other => Err(DomainError::Unknown {
                kind: "origin",
                name: crate::shared::domain::quote(other),
            }),
        }
    }
}

/// The farthest a chain of tickets made by agents goes (D160): a ticket a person made is at depth
/// 0, one an agent made from its run is one deeper than the ticket of that run, and no run at this
/// depth creates another.
pub const MAX_CHAIN_DEPTH: u32 = 2;

/// The most tickets one run creates (D160).
pub const MAX_CREATED_PER_RUN: u32 = 10;

/// Who made a ticket when an agent did (S13, T7.2, D160).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Creation {
    /// The agent that made it.
    pub agent: AgentName,
    /// The run it made it from.
    pub run: RunId,
    /// How deep in a chain of tickets made by agents it is (at least 1).
    pub depth: u32,
}

/// What the agent delivered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TicketResult {
    /// The summary.
    pub summary: String,
    /// The pull requests it opened (URLs).
    pub pull_requests: Vec<String>,
}

/// The provider session of a ticket and the runtime where it lives (a session resumes only there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketSession {
    /// The provider's session id, from the stream's start event.
    pub id: String,
    /// The runtime that holds it.
    pub runtime: String,
}

/// What a new ticket starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketDraft {
    /// Free text; the title is its first line.
    pub title: String,
    /// The description (the first turn gives it to the agent).
    pub description: String,
    /// Where it comes from.
    pub origin: Origin,
    /// `Backlog`, or `Todo` when it is born with work to do.
    pub status: TicketStatus,
}

/// A ticket: the unit of work (D119).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// Its id.
    pub id: TicketId,
    /// The project's name.
    pub project: String,
    /// `PREFIX-N`.
    pub key: TicketKey,
    /// The title.
    pub title: String,
    /// The description.
    pub description: String,
    /// Where it stands.
    pub status: TicketStatus,
    /// What the agent delivered.
    pub result: Option<TicketResult>,
    /// The provider session, to resume it.
    pub session: Option<TicketSession>,
    /// The agent that works on it (D138); none only for a row written before agents existed, which
    /// the claim reads as the project's default.
    pub agent: Option<AgentName>,
    /// Where it was created.
    pub origin: Origin,
    /// The last message the agent has seen (the thread's `seq`).
    pub consumed_messages: u32,
    /// The conversation whose proposal a person confirmed to make it (S9, T5.4); none for any
    /// other ticket. A link only: the run reads nothing of that conversation.
    pub conversation: Option<ConversationId>,
    /// The workspace ticket this one is a child of (S5, D142); none for a ticket with no parent.
    /// Only a project ticket has one, and only a workspace ticket is one.
    pub parent: Option<TicketKey>,
    /// The agent and run that made it, when an agent did (origin `agent`); none for any other.
    pub creation: Option<Creation>,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
    /// The last change, Unix milliseconds.
    pub updated_at: i64,
    /// The revision the store checks before it writes (optimistic concurrency).
    pub rev: u64,
}

impl Ticket {
    /// How deep in a chain of tickets made by agents it is: 0 for one a person made.
    #[must_use]
    pub fn chain_depth(&self) -> u32 {
        self.creation.as_ref().map_or(0, |creation| creation.depth)
    }

    /// A new ticket.
    #[must_use]
    pub fn open(
        id: TicketId,
        project: String,
        key: TicketKey,
        draft: TicketDraft,
        now: i64,
    ) -> Self {
        Self {
            id,
            project,
            key,
            title: title_from(&draft.title),
            description: draft.description,
            status: draft.status,
            result: None,
            session: None,
            agent: None,
            origin: draft.origin,
            consumed_messages: 0,
            conversation: None,
            parent: None,
            creation: None,
            created_at: now,
            updated_at: now,
            rev: 0,
        }
    }

    /// Gives the ticket to another agent. The provider session belongs to the agent that made it,
    /// so the new one starts clean.
    pub fn reassign(&mut self, agent: AgentName, now: i64) {
        if self.agent.as_ref() != Some(&agent) {
            self.session = None;
        }
        self.agent = Some(agent);
        self.updated_at = now;
    }

    /// Moves the ticket along the table.
    ///
    /// # Errors
    /// [`DomainError::TicketTransition`] for a move the table does not declare; nothing changes.
    pub fn transition(&mut self, to: TicketStatus, now: i64) -> Result<(), DomainError> {
        if !self.status.can_become(to) {
            return Err(DomainError::TicketTransition {
                from: self.status,
                to,
            });
        }
        self.status = to;
        self.updated_at = now;
        Ok(())
    }
}

/// The title of a ticket made from free text: its first non-blank line, cut at 120 characters.
#[must_use]
pub fn title_from(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    line.chars().take(MAX_TITLE_CHARS).collect()
}

/// A ticket of a workspace (S5, D142): the inbox, epics and planning that agents read and never
/// write code for. It has no project, its own `ACME-N` key, and no run: a code run belongs to a
/// project ticket. Its `status` is what was stored; with children the one that counts is
/// [`derive_parent_status`] over them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceTicket {
    /// Its id.
    pub id: TicketId,
    /// The workspace it belongs to.
    pub workspace: WorkspaceName,
    /// `PREFIX-N`, from the workspace's own counter.
    pub key: TicketKey,
    /// The title.
    pub title: String,
    /// The description.
    pub description: String,
    /// The stored state; a parent with children shows the derived one instead.
    pub status: TicketStatus,
    /// Where it was created.
    pub origin: Origin,
    /// The conversation whose confirmed proposal made it; none for any other ticket.
    pub conversation: Option<ConversationId>,
    /// The agent and run that made it, when an agent did (origin `agent`).
    pub creation: Option<Creation>,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
    /// The last change, Unix milliseconds.
    pub updated_at: i64,
    /// The revision the store checks before it writes.
    pub rev: u64,
}

impl WorkspaceTicket {
    /// A new workspace ticket.
    #[must_use]
    pub fn open(
        id: TicketId,
        workspace: WorkspaceName,
        key: TicketKey,
        draft: &TicketDraft,
        now: i64,
    ) -> Self {
        Self {
            id,
            workspace,
            key,
            title: title_from(&draft.title),
            description: draft.description.clone(),
            status: draft.status,
            origin: draft.origin,
            conversation: None,
            creation: None,
            created_at: now,
            updated_at: now,
            rev: 0,
        }
    }

    /// Moves the ticket along the table, as a ticket of a project does.
    ///
    /// # Errors
    /// [`DomainError::TicketTransition`] for a move the table does not declare.
    pub fn transition(&mut self, to: TicketStatus, now: i64) -> Result<(), DomainError> {
        if !self.status.can_become(to) {
            return Err(DomainError::TicketTransition {
                from: self.status,
                to,
            });
        }
        self.status = to;
        self.updated_at = now;
        Ok(())
    }
}

/// The state of a workspace parent, derived from its children (S5, D142): done exactly when it has
/// children and every one is done. Otherwise, the first that holds:
///
/// 1. every child is cancelled: `cancelled`;
/// 2. a child is in progress: `in_progress`;
/// 3. a child is blocked: `blocked`;
/// 4. a child is in review: `in_review`;
/// 5. a child is done (and not all of them): `in_progress`, the work started;
/// 6. a child is waiting for a run: `todo`;
/// 7. otherwise (only backlog and cancelled children): `backlog`.
///
/// A parent with no children has no derived state: `None`, and its stored one stands.
#[must_use]
pub fn derive_parent_status(children: &[TicketStatus]) -> Option<TicketStatus> {
    use TicketStatus::{Backlog, Blocked, Cancelled, Done, InProgress, InReview, Todo};
    if children.is_empty() {
        return None;
    }
    let any = |status: TicketStatus| children.contains(&status);
    Some(if children.iter().all(|s| *s == Done) {
        Done
    } else if children.iter().all(|s| *s == Cancelled) {
        Cancelled
    } else if any(InProgress) {
        InProgress
    } else if any(Blocked) {
        Blocked
    } else if any(InReview) {
        InReview
    } else if any(Done) {
        InProgress
    } else if any(Todo) {
        Todo
    } else {
        Backlog
    })
}
