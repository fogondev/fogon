//! Memory domain: values, the `MEMORY.md` format and the recall query. No I/O.

mod format;
mod ids;
mod recall;

pub use format::{ParsedMemory, parse_memory, slug};
pub use ids::{InvalidRoleId, MemoryRef, RoleId};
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
