use async_trait::async_trait;

use crate::memory::domain::{Hit, Proposal, ProposalSummary, RecallQuery, RoleId};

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
/// Recall and proposals exist so far; decisions join them with their use cases.
#[async_trait]
pub trait MemoryPort: Send + Sync {
    /// Search or list the memory of `role` and, when asked, the project's.
    ///
    /// # Errors
    /// [`MemoryError::Backend`] when the backend cannot answer.
    async fn recall(&self, role: &RoleId, query: &RecallQuery) -> Result<Recall, MemoryError>;

    /// Record `proposal` as pending, after the rules that need the role's current entries.
    ///
    /// # Errors
    /// [`MemoryError::Invalid`] when a rule is broken (unknown target, duplicate, pending limit,
    /// uncommitted changes), [`MemoryError::Backend`] when the repo cannot be written.
    async fn propose(&self, proposal: Proposal) -> Result<ProposalSummary, MemoryError>;

    /// The pending proposals of `role`, or of every role, oldest first.
    ///
    /// # Errors
    /// [`MemoryError::Backend`] when the proposals cannot be read.
    async fn proposals(&self, role: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError>;
}
