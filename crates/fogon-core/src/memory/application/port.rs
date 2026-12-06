use async_trait::async_trait;

use crate::memory::domain::{
    ChangeKind, Hit, MemoryRef, Proposal, ProposalId, ProposalSummary, Reason, RecallQuery, RoleId,
};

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

    /// What the human sees: every readable pending proposal (valid or not, of `role` or of every
    /// role, oldest first) and the files that could not be read.
    ///
    /// # Errors
    /// [`MemoryError::Backend`] when `proposals/` cannot be read.
    async fn inbox(&self, role: Option<&RoleId>) -> Result<Inbox, MemoryError>;

    /// The change `id` would make to its role's `MEMORY.md`, computed without writing.
    ///
    /// # Errors
    /// [`MemoryError::Invalid`] when there is no such pending proposal or its file is unreadable.
    async fn preview(&self, id: &ProposalId) -> Result<Preview, MemoryError>;

    /// Apply a pending proposal to `MEMORY.md` and delete it, in one commit, after validating it
    /// again as propose does.
    ///
    /// # Errors
    /// [`MemoryError::Invalid`] when it is unknown, unreadable, breaks a rule or no longer
    /// applies (it stays pending), [`MemoryError::Backend`] when the repo cannot be written.
    async fn approve(&self, id: &ProposalId) -> Result<Decided, MemoryError>;

    /// Delete a pending proposal, readable or not, in one commit that records `reason`.
    ///
    /// # Errors
    /// [`MemoryError::Invalid`] when there is no such proposal, [`MemoryError::Backend`] when the
    /// repo cannot be written.
    async fn reject(&self, id: &ProposalId, reason: &Reason) -> Result<Decided, MemoryError>;

    /// Remove an approved entry from its role's `MEMORY.md`, in one commit that records `reason`.
    ///
    /// # Errors
    /// [`MemoryError::Invalid`] when there is no such entry, [`MemoryError::Backend`] when the
    /// repo cannot be written.
    async fn forget(&self, target: &MemoryRef, reason: &Reason) -> Result<Decided, MemoryError>;
}

/// A file of `proposals/` that is not a usable proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The file name.
    pub file: String,
    /// Why: bad JSON, a role that fails `RoleId` or has no memory, an `id` that differs from the
    /// file name, a shape that fits no kind.
    pub reason: String,
}

/// The pending proposals as the human sees them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inbox {
    /// Readable proposals, oldest first. They may still break a rule; approval refuses them.
    pub pending: Vec<Proposal>,
    /// Files in `proposals/` named `<uuid v7>.json` that could not be used.
    pub unreadable: Vec<Unreadable>,
}

/// A proposal and what approving it would do to the role's memory file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// The proposal.
    pub proposal: Proposal,
    /// The file it changes, relative to the memory repo.
    pub path: String,
    /// The file as it is now.
    pub before: String,
    /// The file after approval, or why approval would refuse.
    pub after: Result<String, String>,
}

/// What a decision did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    /// The role whose memory or proposals changed; none for a malformed proposal that was rejected.
    pub role: Option<RoleId>,
    /// The kind of change an approval applied.
    pub kind: Option<ChangeKind>,
    /// The entry's title, or the ref forgotten.
    pub label: String,
    /// Short id of the commit that recorded it.
    pub commit: String,
}
