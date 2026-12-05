//! Memory domain.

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
