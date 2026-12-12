use super::run::RunStatus;
use super::ticket::TicketStatus;

/// A rule of the work domain that a request broke.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// A ticket move that the table does not declare.
    #[error("a ticket cannot go from {from:?} to {to:?}")]
    TicketTransition {
        /// Where it is.
        from: TicketStatus,
        /// Where it was asked to go.
        to: TicketStatus,
    },
    /// A run move that the table does not declare.
    #[error("a run cannot go from {from:?} to {to:?}")]
    RunTransition {
        /// Where it is.
        from: RunStatus,
        /// Where it was asked to go.
        to: RunStatus,
    },
    /// A project key prefix or a ticket key that is not `PREFIX-N`.
    #[error("invalid ticket key: {0}")]
    InvalidKey(String),
    /// A status or kind name that is not one of the known ones.
    #[error("unknown {kind}: {name}")]
    Unknown {
        /// What was being read.
        kind: &'static str,
        /// The name, quoted.
        name: String,
    },
    /// A message with no text.
    #[error("a message needs text")]
    EmptyMessage,
    /// A message over the cap.
    #[error("a message is at most 16 KiB")]
    MessageTooLong,
    /// A batch with a hole: the runtime must resend from `expected_seq`.
    #[error("events out of order: expected seq {expected_seq}")]
    SeqGap {
        /// The next seq the orchestrator will take.
        expected_seq: u64,
    },
    /// A batch over 256 events.
    #[error("a batch has at most 256 events")]
    BatchTooLarge,
    /// A tool argument the control plane refuses.
    #[error("{0}")]
    Invalid(String),
    /// A message to a conversation whose turns have spent its token budget (S9, T5.3): nothing is
    /// stored and no turn is queued.
    #[error("this conversation spent its token budget ({spent} of {budget} tokens)")]
    BudgetExhausted {
        /// What its turns spent.
        spent: u64,
        /// What it could spend.
        budget: u64,
    },
    /// A message to, or a decision in, a conversation whose agent was deleted (D152): it is
    /// read-only history for good.
    #[error("this conversation's agent was deleted")]
    AgentDeleted,
    /// An event over 16 KiB that the runtime did not cut.
    #[error("an event is at most 16 KiB")]
    EventTooLarge,
}
