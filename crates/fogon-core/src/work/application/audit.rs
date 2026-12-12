//! The audit trail (S3, D140): every state-changing request records who did it. The actor is a
//! kind, an id and a label rather than a token, so an SSO later maps a user to a membership with a
//! role and the trail does not change.
//!
//! Only metadata is kept: never a request body and never a secret. A retention cap is not
//! designed yet (the log only grows).

use async_trait::async_trait;

use super::WorkError;
use crate::work::domain::WorkspaceName;

/// What kind of actor made a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorKind {
    /// The orchestrator's operator.
    Operator,
    /// An administrator of a workspace.
    Admin,
    /// A member of a workspace.
    Member,
    /// A registered runtime.
    Runtime,
    /// Someone holding a registration token.
    Registration,
}

impl ActorKind {
    /// The name stored and shown.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Admin => "admin",
            Self::Member => "member",
            Self::Runtime => "runtime",
            Self::Registration => "registration",
        }
    }

    /// Reads a stored name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::Operator,
            Self::Admin,
            Self::Member,
            Self::Runtime,
            Self::Registration,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// Who did something: today the token a request carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// What kind of actor.
    pub kind: ActorKind,
    /// A stable id (a token's id today; a user's later).
    pub id: String,
    /// A name for people ("alice's laptop").
    pub label: String,
}

/// How the request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditOutcome {
    /// It was done.
    Ok,
    /// It was refused with this HTTP status (403, 404, 409, ...).
    Refused(u16),
}

impl AuditOutcome {
    /// The outcome of a response with this status.
    #[must_use]
    pub fn of_status(status: u16) -> Self {
        if status < 400 {
            Self::Ok
        } else {
            Self::Refused(status)
        }
    }
}

/// One state-changing request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// Its position in the log, assigned by the store (zero until stored): the cursor of a page.
    pub id: u64,
    /// When, Unix milliseconds.
    pub at: i64,
    /// The workspace it was done in; none for operator-level actions (creating a workspace).
    pub workspace: Option<WorkspaceName>,
    /// Who.
    pub actor: Actor,
    /// What, a stable name such as `agent.create`.
    pub action: String,
    /// On what (an agent's name, a ticket key): never free text from a body.
    pub subject: String,
    /// How it ended.
    pub outcome: AuditOutcome,
}

/// Which entries a page lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditQuery {
    /// The workspace whose entries are listed.
    pub workspace: WorkspaceName,
    /// Whether the operator-level entries (no workspace) come with them.
    pub with_operator_level: bool,
    /// Only entries older than this id (the previous page's last one).
    pub before: Option<u64>,
    /// The page's size.
    pub limit: u32,
}

/// Where the audit trail lives.
#[async_trait]
pub trait AuditLog: Send + Sync {
    /// Adds an entry; the store assigns its id.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn append(&self, entry: &AuditEntry) -> Result<(), WorkError>;

    /// A page of entries, newest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn list(&self, query: &AuditQuery) -> Result<Vec<AuditEntry>, WorkError>;
}

/// An [`AuditLog`] that keeps nothing: for a server built without one.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoAuditLog;

#[async_trait]
impl AuditLog for NoAuditLog {
    async fn append(&self, _entry: &AuditEntry) -> Result<(), WorkError> {
        Ok(())
    }

    async fn list(&self, _query: &AuditQuery) -> Result<Vec<AuditEntry>, WorkError> {
        Ok(Vec::new())
    }
}
