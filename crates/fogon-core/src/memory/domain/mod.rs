//! Memory domain: values, the `MEMORY.md` format and the recall query. No I/O.

mod apply;
mod format;
mod hidden;
mod ids;
mod proposal;
mod reason;
mod recall;

pub use apply::{apply_change, unified_diff};
pub use format::{ParsedMemory, parse_memory, slug};
pub use hidden::{code_point_label, escape_hidden, first_hidden, is_hidden};
pub use ids::{InvalidRoleId, InvalidRoleRef, MemoryRef, RoleId};
pub use proposal::{
    Change, ChangeKind, InvalidProposal, InvalidProposalId, InvalidTaskKey, MAX_BODY_CHARS,
    MAX_PENDING, MAX_REASON_CHARS, MAX_TITLE_CHARS, MIN_TITLE_CHARS, Proposal, ProposalDraft,
    ProposalId, ProposalStamp, ProposalSummary, TaskKey, normalize_text,
};
pub use reason::{InvalidReason, MAX_DECISION_REASON_CHARS, Reason};
pub use recall::{
    DEFAULT_LIMIT, Entry, EntrySource, Hit, InvalidRecall, MAX_LIMIT, MAX_QUERY_CHARS, RecallQuery,
};

/// Where a memory entry lives and who sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryScope {
    /// Learned by a role and shared by every agent of that role (D13).
    Role,
    /// Knowledge about one project.
    Project,
    /// What happened in one task.
    Episodic,
}
