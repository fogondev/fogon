use crate::factory::application::StateError;

/// Why a report or a board failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetricsError {
    /// The state failed.
    #[error("{0}")]
    State(#[from] StateError),
    /// The board was asked for a project the factory does not have.
    #[error("no such project")]
    UnknownProject,
    /// A token sum does not fit in 64 bits.
    #[error("token totals overflow")]
    Overflow,
}
