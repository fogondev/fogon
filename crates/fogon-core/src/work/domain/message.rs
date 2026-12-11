use super::error::DomainError;
use super::ids::{MessageId, TicketId};

/// The cap of a message's text.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    /// A person, from the app, the CLI or the API.
    Human,
    /// The project's agent.
    Agent,
}

impl Author {
    /// The name stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }

    /// Reads a stored name.
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for any other name.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        match name {
            "human" => Ok(Self::Human),
            "agent" => Ok(Self::Agent),
            other => Err(DomainError::Unknown {
                kind: "author",
                name: crate::shared::domain::quote(other),
            }),
        }
    }
}

/// A message before the store numbers it inside its ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    /// Its id.
    pub id: MessageId,
    /// The ticket thread it belongs to.
    pub ticket: TicketId,
    /// Who wrote it.
    pub author: Author,
    /// The text.
    pub text: String,
    /// The client's retry key: the same one never stores a second message.
    pub submission_id: Option<String>,
    /// When it was posted, Unix milliseconds.
    pub created_at: i64,
}

impl NewMessage {
    /// Checks the text.
    ///
    /// # Errors
    /// [`DomainError::EmptyMessage`] for blank text; [`DomainError::MessageTooLong`] over 16 KiB.
    pub fn new(
        id: MessageId,
        ticket: TicketId,
        author: Author,
        text: &str,
        created_at: i64,
    ) -> Result<Self, DomainError> {
        if text.trim().is_empty() {
            return Err(DomainError::EmptyMessage);
        }
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(DomainError::MessageTooLong);
        }
        Ok(Self {
            id,
            ticket,
            author,
            text: text.to_owned(),
            submission_id: None,
            created_at,
        })
    }

    /// Adds the client's retry key.
    #[must_use]
    pub fn with_submission(mut self, submission_id: Option<String>) -> Self {
        self.submission_id = submission_id;
        self
    }

    /// The stored message, numbered `seq` (from 1) inside its ticket.
    #[must_use]
    pub fn numbered(self, seq: u32) -> Message {
        Message {
            id: self.id,
            ticket: self.ticket,
            seq,
            author: self.author,
            text: self.text,
            submission_id: self.submission_id,
            created_at: self.created_at,
        }
    }
}

/// A message of a ticket's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Its id.
    pub id: MessageId,
    /// The ticket.
    pub ticket: TicketId,
    /// Its place in the thread, from 1.
    pub seq: u32,
    /// Who wrote it.
    pub author: Author,
    /// The text.
    pub text: String,
    /// The client's retry key.
    pub submission_id: Option<String>,
    /// When it was posted, Unix milliseconds.
    pub created_at: i64,
}
