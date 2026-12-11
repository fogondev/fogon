//! An issue's thread as the workflow left it: who created the issue and who wrote each comment.
//! Memory reads it to tell verified outcomes (gate verdicts) from text anyone could write, and
//! trusted authors from untrusted ones.

use crate::factory::domain::{RemoteId, Timestamp};

/// What kind of account wrote something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorKind {
    /// A member of the workspace: a person.
    Member,
    /// An agent of the workspace.
    Agent,
    /// Anything else the orchestrator reports, by its name: never trusted.
    Other(String),
}

impl AuthorKind {
    /// The kind for an orchestrator's name of it.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "member" => Self::Member,
            "agent" => Self::Agent,
            other => Self::Other(other.to_owned()),
        }
    }

    /// Whether the workspace vouches for this account.
    #[must_use]
    pub fn is_trusted(&self) -> bool {
        matches!(self, Self::Member | Self::Agent)
    }
}

/// Who wrote something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    /// The kind of account.
    pub kind: AuthorKind,
    /// The account's ID in the orchestrator.
    pub id: RemoteId,
}

/// An issue as a run refers to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRef {
    /// The orchestrator's ID.
    pub id: RemoteId,
    /// The key people use, for example `FOGO-116`.
    pub key: String,
    /// Its workflow status key, for example `in_dev` or `done`.
    pub status: String,
}

/// One comment of a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadComment {
    /// Who wrote it.
    pub author: Author,
    /// Its text, as written.
    pub body: String,
    /// When it was written.
    pub at: Timestamp,
    /// How many files are attached to it.
    pub attachments: usize,
    /// When its text was last changed, when the orchestrator says (contract 1.10.0).
    pub updated_at: Option<Timestamp>,
    /// How many times it was written: 1 for a comment never edited, when the orchestrator says.
    pub revision: Option<u64>,
}

/// An issue's thread, comments oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueThread {
    /// The issue.
    pub issue: IssueRef,
    /// Who created it.
    pub creator: Author,
    /// Its comments, oldest first.
    pub comments: Vec<ThreadComment>,
    /// Whether the orchestrator left comments out: then who wrote the rest is unknown.
    pub truncated: bool,
}

#[cfg(test)]
mod tests {
    use super::AuthorKind;

    #[test]
    fn only_members_and_agents_are_trusted() {
        assert!(AuthorKind::from_name("member").is_trusted());
        assert!(AuthorKind::from_name("agent").is_trusted());
        let other = AuthorKind::from_name("system");
        assert_eq!(other, AuthorKind::Other("system".to_owned()));
        assert!(!other.is_trusted());
        assert!(
            !AuthorKind::from_name("Member").is_trusted(),
            "names are exact"
        );
    }
}
