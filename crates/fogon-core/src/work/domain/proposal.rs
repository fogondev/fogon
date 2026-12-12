//! Ticket proposals (S9, T5.4, D145): how a conversation turns into work. The agent proposes a
//! ticket with the `propose_ticket` tool; nothing exists until a person confirms it in the app.
//! A proposal is attached to its conversation and says what the ticket(s) would be: no ticket, no
//! run, no key.

use super::error::DomainError;
use super::ids::{ConversationId, ProposalId, TicketId};
use super::ticket::MAX_TITLE_CHARS;

/// The longest title of a proposed ticket, in characters: a ticket's own limit.
pub const MAX_PROPOSED_TITLE_CHARS: usize = MAX_TITLE_CHARS;
/// The longest description of a proposed ticket, in bytes.
pub const MAX_PROPOSED_DESCRIPTION_BYTES: usize = 8_000;
/// The most acceptance criteria of a proposed ticket.
pub const MAX_CRITERIA: usize = 20;
/// The longest acceptance criterion, in characters.
pub const MAX_CRITERION_CHARS: usize = 500;
/// The most children a proposal carries.
pub const MAX_CHILDREN: usize = 10;
/// The most proposals of a conversation waiting for a person: a conversation cannot flood the app.
pub const MAX_PENDING_PROPOSALS: usize = 5;

/// Where a proposal stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalStatus {
    /// Waiting for a person.
    Pending,
    /// A person confirmed it: its tickets exist.
    Confirmed,
    /// A person turned it down: nothing was created.
    Rejected,
}

impl ProposalStatus {
    /// The name stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Confirmed => "confirmed",
            Self::Rejected => "rejected",
        }
    }

    /// Reads a stored name.
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for any other name.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        match name {
            "pending" => Ok(Self::Pending),
            "confirmed" => Ok(Self::Confirmed),
            "rejected" => Ok(Self::Rejected),
            other => Err(DomainError::Unknown {
                kind: "proposal status",
                name: crate::shared::domain::quote(other),
            }),
        }
    }
}

/// What a proposed ticket says: the agent's words, checked and bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedTicket {
    /// One line, 1 to 120 characters.
    pub title: String,
    /// What to do and why; at most 8000 bytes, may be empty.
    pub description: String,
    /// How a person will know it is done: 1 to 20 lines of at most 500 characters.
    pub acceptance_criteria: Vec<String>,
}

impl ProposedTicket {
    /// Checks and trims what the agent sent.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for a blank or long title (or one with a line break), a long
    /// description, or no criteria, too many, or a blank, long or multi-line one.
    pub fn new(
        title: &str,
        description: &str,
        acceptance_criteria: &[String],
    ) -> Result<Self, DomainError> {
        let title = title.trim();
        if title.is_empty()
            || title.chars().count() > MAX_PROPOSED_TITLE_CHARS
            || title.chars().any(char::is_control)
        {
            return Err(DomainError::Invalid(format!(
                "a proposed title is 1 to {MAX_PROPOSED_TITLE_CHARS} characters on one line"
            )));
        }
        let description = description.trim();
        if description.len() > MAX_PROPOSED_DESCRIPTION_BYTES {
            return Err(DomainError::Invalid(format!(
                "a proposed description is at most {MAX_PROPOSED_DESCRIPTION_BYTES} bytes"
            )));
        }
        if acceptance_criteria.is_empty() || acceptance_criteria.len() > MAX_CRITERIA {
            return Err(DomainError::Invalid(format!(
                "a proposed ticket has 1 to {MAX_CRITERIA} acceptance criteria"
            )));
        }
        let mut criteria = Vec::with_capacity(acceptance_criteria.len());
        for criterion in acceptance_criteria {
            let criterion = criterion.trim();
            if criterion.is_empty()
                || criterion.chars().count() > MAX_CRITERION_CHARS
                || criterion.chars().any(char::is_control)
            {
                return Err(DomainError::Invalid(format!(
                    "an acceptance criterion is 1 to {MAX_CRITERION_CHARS} characters on one line"
                )));
            }
            criteria.push(criterion.to_owned());
        }
        Ok(Self {
            title: title.to_owned(),
            description: description.to_owned(),
            acceptance_criteria: criteria,
        })
    }

    /// The description the ticket is born with: the agent's text, then the criteria as a list
    /// (a ticket has no field of its own for them), so the work run reads them from the ticket.
    #[must_use]
    pub fn ticket_description(&self) -> String {
        let criteria: Vec<String> = self
            .acceptance_criteria
            .iter()
            .map(|c| format!("- {c}"))
            .collect();
        let criteria = criteria.join("\n");
        if self.description.is_empty() {
            format!("Acceptance criteria:\n{criteria}")
        } else {
            format!("{}\n\nAcceptance criteria:\n{criteria}", self.description)
        }
    }
}

/// A child of a proposal: a ticket for one project of the workspace (the Architect's split).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedChild {
    /// The project it is for.
    pub project: String,
    /// What it says.
    pub ticket: ProposedTicket,
}

impl ProposedChild {
    /// A child for `project`.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for a blank project name or any error of [`ProposedTicket::new`].
    pub fn new(
        project: &str,
        title: &str,
        description: &str,
        acceptance_criteria: &[String],
    ) -> Result<Self, DomainError> {
        let project = project.trim();
        if project.is_empty()
            || project.chars().count() > 100
            || project.chars().any(char::is_control)
        {
            return Err(DomainError::Invalid(
                "a child names its project (1 to 100 characters)".to_owned(),
            ));
        }
        Ok(Self {
            project: project.to_owned(),
            ticket: ProposedTicket::new(title, description, acceptance_criteria)?,
        })
    }
}

/// A proposal of a conversation: a ticket (and, for the workspace-level agent, children) a person
/// may confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketProposal {
    /// Its id.
    pub id: ProposalId,
    /// The conversation it was made in.
    pub conversation: ConversationId,
    /// The ticket in the conversation's project; for a conversation of the whole workspace it is
    /// the parent, which has no project yet (workspace tickets arrive with T7.1).
    pub ticket: ProposedTicket,
    /// The tickets for other projects; only a workspace-level agent proposes them.
    pub children: Vec<ProposedChild>,
    /// Where it stands.
    pub status: ProposalStatus,
    /// The tickets a confirmation created, in order; empty until then and after a rejection.
    pub tickets: Vec<TicketId>,
    /// When it was proposed, Unix milliseconds.
    pub created_at: i64,
    /// When a person decided it, Unix milliseconds.
    pub decided_at: Option<i64>,
}

impl TicketProposal {
    /// A new pending proposal.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for more than 10 children.
    pub fn pending(
        id: ProposalId,
        conversation: ConversationId,
        ticket: ProposedTicket,
        children: Vec<ProposedChild>,
        now: i64,
    ) -> Result<Self, DomainError> {
        if children.len() > MAX_CHILDREN {
            return Err(DomainError::Invalid(format!(
                "a proposal has at most {MAX_CHILDREN} children"
            )));
        }
        Ok(Self {
            id,
            conversation,
            ticket,
            children,
            status: ProposalStatus::Pending,
            tickets: Vec::new(),
            created_at: now,
            decided_at: None,
        })
    }
}
