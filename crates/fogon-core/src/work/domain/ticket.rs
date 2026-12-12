use std::str::FromStr;

use super::agent::AgentName;
use super::error::DomainError;
use super::ids::{ConversationId, TicketId};
use super::key::TicketKey;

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
            other => Err(DomainError::Unknown {
                kind: "origin",
                name: crate::shared::domain::quote(other),
            }),
        }
    }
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
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
    /// The last change, Unix milliseconds.
    pub updated_at: i64,
    /// The revision the store checks before it writes (optimistic concurrency).
    pub rev: u64,
}

impl Ticket {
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
