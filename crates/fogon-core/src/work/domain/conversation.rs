//! Conversations (S9, D145): talking with an agent is not a ticket. A conversation belongs to a
//! workspace and an agent, optionally to one project of that workspace, and keeps the provider
//! session its turns resume. Its messages are their own thread, numbered from 1.

use super::agent::AgentName;
use super::error::DomainError;
use super::ids::{ConversationId, MessageId, TicketId};
use super::key::{KeyPrefix, TicketKey};
use super::message::{Author, MAX_MESSAGE_BYTES, Message};
use super::ticket::{Origin, Ticket, TicketDraft, TicketStatus};
use super::workspace::WorkspaceName;

/// The longest title of a conversation, in characters.
pub const MAX_CONVERSATION_TITLE_CHARS: usize = 120;

/// The title of a conversation nobody named.
pub const DEFAULT_CONVERSATION_TITLE: &str = "New conversation";

/// The longest provider session id a conversation stores, in characters.
const MAX_PROVIDER_SESSION_CHARS: usize = 200;

/// Whether a conversation takes messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationStatus {
    /// It takes messages.
    Open,
    /// It is over: it stays readable and takes nothing more.
    Closed,
}

impl ConversationStatus {
    /// The name stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }

    /// Reads a stored name.
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for any other name.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        match name {
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            other => Err(DomainError::Unknown {
                kind: "conversation status",
                name: crate::shared::domain::quote(other),
            }),
        }
    }
}

/// A conversation with an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// Its id.
    pub id: ConversationId,
    /// The workspace it belongs to.
    pub workspace: WorkspaceName,
    /// The agent that answers.
    pub agent: AgentName,
    /// The project it is about; none for a conversation of the whole workspace.
    pub project: Option<String>,
    /// What it is called (1 to 120 characters).
    pub title: String,
    /// The provider session its turns resume; none until the first turn ran (T5.2).
    pub provider_session: Option<String>,
    /// Whether it takes messages.
    pub status: ConversationStatus,
    /// Whether it closed because its agent was deleted (D152): it stays as read-only history,
    /// answers `agent_deleted` to a message, and a new agent of the same name does not take it.
    pub agent_deleted: bool,
    /// When it was opened, Unix milliseconds.
    pub created_at: i64,
    /// The last change (a message, a session, the close), Unix milliseconds.
    pub updated_at: i64,
    /// The tokens (input plus output) its turns have spent. The control plane fills it from the
    /// turns when it hands a conversation out; a store keeps no copy, so it reads zero there.
    pub spent_tokens: u64,
    /// The tokens it may spend over all its turns: the agent's `talk.budget_tokens`, or the
    /// default. Filled like `spent_tokens`.
    pub budget_tokens: u64,
}

impl Conversation {
    /// A new open conversation. A blank `title` takes [`DEFAULT_CONVERSATION_TITLE`].
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for a title over 120 characters or one with a control character.
    #[allow(clippy::too_many_arguments)] // the six fields a conversation is born with
    pub fn open(
        id: ConversationId,
        workspace: WorkspaceName,
        agent: AgentName,
        project: Option<String>,
        title: &str,
        now: i64,
    ) -> Result<Self, DomainError> {
        let title = title.trim();
        let title = if title.is_empty() {
            DEFAULT_CONVERSATION_TITLE
        } else {
            title
        };
        if title.chars().count() > MAX_CONVERSATION_TITLE_CHARS
            || title.chars().any(char::is_control)
        {
            return Err(DomainError::Invalid(format!(
                "a conversation title is at most {MAX_CONVERSATION_TITLE_CHARS} characters on one line"
            )));
        }
        Ok(Self {
            id,
            workspace,
            agent,
            project,
            title: title.to_owned(),
            provider_session: None,
            status: ConversationStatus::Open,
            agent_deleted: false,
            created_at: now,
            updated_at: now,
            spent_tokens: 0,
            budget_tokens: super::DEFAULT_TALK_BUDGET_TOKENS,
        })
    }

    /// Whether its turns have spent all the budget.
    #[must_use]
    pub fn budget_spent(&self) -> bool {
        self.spent_tokens >= self.budget_tokens
    }
}

/// The prefix of the key a conversation shows where the runtime expects a ticket's.
const TALK_KEY_PREFIX: &str = "TALK";

impl Conversation {
    /// The ticket the runtime's machinery sees for a turn: a value built here, never stored, so
    /// the prompt, the workspace and the memory read what they always read. Its id is the
    /// conversation's, its key `TALK-<n>` (one per conversation, so the memory's served log of
    /// one conversation never mixes with another's) and it is in progress.
    ///
    /// # Panics
    /// Never: the prefix and the number are constants the key accepts.
    #[must_use]
    pub fn as_ticket(&self) -> Ticket {
        // FNV-1a of the conversation id, never zero: stable, and different per conversation.
        let hash = self.id.as_str().bytes().fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        let key = KeyPrefix::new(TALK_KEY_PREFIX)
            .and_then(|prefix| TicketKey::new(prefix, hash.max(1)))
            .unwrap_or_else(|_| unreachable!("TALK-<n> is a valid key"));
        let mut ticket = Ticket::open(
            TicketId::new(self.id.as_str()),
            self.project.clone().unwrap_or_default(),
            key,
            TicketDraft {
                title: self.title.clone(),
                description: String::new(),
                origin: Origin::Chat,
                status: TicketStatus::InProgress,
            },
            self.created_at,
        );
        ticket.agent = Some(self.agent.clone());
        ticket
    }
}

impl ConversationMessage {
    /// The message as the runtime's task carries it (a task carries ticket messages): the
    /// conversation's id stands where the ticket's goes.
    #[must_use]
    pub fn as_message(&self) -> Message {
        Message {
            id: MessageId::new(format!("{}-{}", self.conversation, self.seq)),
            ticket: TicketId::new(self.conversation.as_str()),
            seq: self.seq,
            author: self.author,
            text: self.text.clone(),
            submission_id: None,
            created_at: self.at,
        }
    }
}

/// Checks a provider session id: 1 to 200 characters with no whitespace or control character.
///
/// # Errors
/// [`DomainError::Invalid`] for any other text.
pub fn validate_provider_session(id: &str) -> Result<(), DomainError> {
    let ok = !id.is_empty()
        && id.chars().count() <= MAX_PROVIDER_SESSION_CHARS
        && !id.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "a provider session id is 1 to {MAX_PROVIDER_SESSION_CHARS} characters with no whitespace"
        )))
    }
}

/// A message of a conversation before the store numbers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewConversationMessage {
    /// The conversation.
    pub conversation: ConversationId,
    /// Who wrote it.
    pub author: Author,
    /// The text.
    pub text: String,
    /// When it was posted, Unix milliseconds.
    pub at: i64,
}

impl NewConversationMessage {
    /// Checks the text.
    ///
    /// # Errors
    /// [`DomainError::EmptyMessage`] for blank text; [`DomainError::MessageTooLong`] over 16 KiB.
    pub fn new(
        conversation: ConversationId,
        author: Author,
        text: &str,
        at: i64,
    ) -> Result<Self, DomainError> {
        if text.trim().is_empty() {
            return Err(DomainError::EmptyMessage);
        }
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(DomainError::MessageTooLong);
        }
        Ok(Self {
            conversation,
            author,
            text: text.to_owned(),
            at,
        })
    }

    /// The stored message, numbered `seq` (from 1) inside its conversation.
    #[must_use]
    pub fn numbered(self, seq: u32) -> ConversationMessage {
        ConversationMessage {
            conversation: self.conversation,
            seq,
            author: self.author,
            text: self.text,
            at: self.at,
        }
    }
}

/// A message of a conversation's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationMessage {
    /// The conversation.
    pub conversation: ConversationId,
    /// Its place in the thread, from 1.
    pub seq: u32,
    /// Who wrote it.
    pub author: Author,
    /// The text.
    pub text: String,
    /// When it was posted, Unix milliseconds.
    pub at: i64,
}
