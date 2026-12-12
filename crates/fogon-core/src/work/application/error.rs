use crate::work::domain::DomainError;

/// Why a use case or the store refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkError {
    /// A project, ticket, run or message that does not exist.
    #[error("{kind} {id} not found")]
    NotFound {
        /// What was looked for.
        kind: &'static str,
        /// Its id or key, quoted.
        id: String,
    },
    /// A rule of the domain: a forbidden move, a bad key, a gap in the events.
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// The caller no longer holds the run: its lease expired or it never had it. A runtime that
    /// hears this must kill the agent process (`409 lease_lost`).
    #[error("run {run} is not held by the caller (lease_lost)")]
    LeaseLost {
        /// The run's id.
        run: String,
    },
    /// Two writers raced, or a unique value is taken (a key prefix, a message already stored).
    /// The step can be read again and retried.
    #[error("conflict: {0}")]
    Conflict(String),
    /// The caller is known but not allowed to do this (a member editing an agent): `403`. It is
    /// not an availability problem, so a client must not retry it nor call the service down.
    #[error("not allowed: {0}")]
    Forbidden(String),
    /// The store cannot be reached or written.
    #[error("work store unavailable: {0}")]
    Unavailable(String),
    /// A stored row that does not look like the schema.
    #[error("work store corrupt: {0}")]
    Corrupt(String),
}
