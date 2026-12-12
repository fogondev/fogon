use std::fmt;

use super::error::DomainError;
use super::key::KeyPrefix;

/// The name of the workspace that local mode and every project from before workspaces live in.
pub const DEFAULT_WORKSPACE: &str = "default";

/// The longest workspace name.
const MAX_WORKSPACE_CHARS: usize = 32;

/// Whether `text` is 1 to 32 characters of `a-z0-9-` that start with a letter: the rule of the
/// names of a workspace and of an agent.
pub(super) fn is_valid_name(text: &str) -> bool {
    (1..=MAX_WORKSPACE_CHARS).contains(&text.len())
        && text.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The longest a name of this kind may be.
pub(super) const MAX_NAME_CHARS: usize = MAX_WORKSPACE_CHARS;

/// The name of a workspace: 1 to 32 characters of `a-z0-9-`, starting with a letter.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkspaceName(String);

impl WorkspaceName {
    /// Checks a name.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] unless it is 1 to 32 characters of `a-z0-9-` that start
    /// with a letter.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        if is_valid_name(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(DomainError::Invalid(format!(
                "invalid workspace name: it is 1 to 32 characters of a-z0-9- that start with a letter, got {}",
                crate::shared::domain::quote(text)
            )))
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for WorkspaceName {
    /// The [`DEFAULT_WORKSPACE`].
    fn default() -> Self {
        Self(DEFAULT_WORKSPACE.to_owned())
    }
}

impl fmt::Display for WorkspaceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A workspace as the orchestrator keeps it: the group its projects belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// Its name.
    pub name: WorkspaceName,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
    /// The prefix of its own tickets (`ACME` in `ACME-3`, S5, D142); none until one is set, and
    /// then the workspace takes no tickets. Unique across the workspaces and the projects.
    pub key_prefix: Option<KeyPrefix>,
}

impl Workspace {
    /// A workspace created at `created_at`, with no ticket prefix yet.
    #[must_use]
    pub fn new(name: WorkspaceName, created_at: i64) -> Self {
        Self {
            name,
            created_at,
            key_prefix: None,
        }
    }

    /// The same workspace with the prefix of its tickets.
    #[must_use]
    pub fn with_key_prefix(mut self, prefix: Option<KeyPrefix>) -> Self {
        self.key_prefix = prefix;
        self
    }
}
