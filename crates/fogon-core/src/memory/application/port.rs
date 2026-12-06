use async_trait::async_trait;

use crate::memory::domain::{Hit, RecallQuery, RoleId};

/// What a recall found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recall {
    /// The hits, best first (with a query) or in file order (without).
    pub hits: Vec<Hit>,
    /// Human-readable notes: what was left out, what is not available.
    pub notes: Vec<String>,
}

/// Why a memory operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    /// The input broke a rule of the contract; the text names the field.
    #[error("{0}")]
    Invalid(String),
    /// The backend failed (I/O, index).
    #[error("{0}")]
    Backend(String),
}

/// The memory of the brigade, behind the one MCP server the agents see (D9).
///
/// Only `recall` exists for now; proposals and decisions join it with their use cases.
#[async_trait]
pub trait MemoryPort: Send + Sync {
    /// Search or list the memory of `role` and, when asked, the project's.
    ///
    /// # Errors
    /// [`MemoryError::Backend`] when the backend cannot answer.
    async fn recall(&self, role: &RoleId, query: &RecallQuery) -> Result<Recall, MemoryError>;
}
