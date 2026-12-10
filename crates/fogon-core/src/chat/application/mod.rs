//! The chat's port to the orchestrator.

use async_trait::async_trait;

use super::domain::{AgentRuntime, RemoteMessage};
use crate::factory::application::{OrchestratorError, StateError};
use crate::factory::domain::{RemoteId, StateScope};
use crate::workflow::domain::Author;

/// The chat session fogond keeps for a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSession {
    /// The project's factory name.
    pub project: String,
    /// The orchestrator's session id.
    pub session: RemoteId,
    /// The agent the session was created with.
    pub cos_agent: RemoteId,
    /// The orchestrator's creation time, epoch milliseconds.
    pub created_at: i64,
}

/// Where fogond remembers each project's chat session. No message text is stored.
#[async_trait]
pub trait ChatSessionStore: Send + Sync {
    /// Stores the project's session, replacing the one it had.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn put_chat_session(
        &self,
        scope: &StateScope,
        session: &StoredSession,
    ) -> Result<(), StateError>;

    /// Every stored session of the scope.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn chat_sessions(&self, scope: &StateScope) -> Result<Vec<StoredSession>, StateError>;
}

/// Why a chat call failed. None of these carries text from the orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    /// Unreachable, a 5xx, or a body fogond cannot use.
    #[error("the orchestrator is unavailable")]
    Unavailable,
    /// The session is missing or not the caller's (404 or 403 on its path).
    #[error("the chat session is gone")]
    SessionGone,
    /// The orchestrator refused to create the session (400, 403 or 404), or a send (400).
    #[error("the orchestrator refused the chat session")]
    Rejected,
    /// The token was refused.
    #[error("the orchestrator rejected the credentials")]
    Unauthorized,
    /// The orchestrator refused a send for a reason that is not the request's shape (409: an archived
    /// session or agent, no runtime, or the same `submission_id` with another payload).
    #[error("the orchestrator did not accept the message")]
    Conflict,
}

/// A chat session as the orchestrator lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// Its id.
    pub id: RemoteId,
    /// The agent it is held with.
    pub agent: RemoteId,
    /// Creation time, epoch milliseconds.
    pub created_at: i64,
    /// Whether it is active (not archived).
    pub active: bool,
    /// The user that created it, when the orchestrator says.
    pub creator: Option<String>,
}

/// The orchestrator's own cursor to an older page, opaque to everything but the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageToken(pub String);

/// One page of a session's messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The messages, oldest first.
    pub messages: Vec<RemoteMessage>,
    /// The cursor to the next older page; `None` on the oldest page.
    pub older: Option<PageToken>,
}

/// Whether the Chief of Staff is in a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CosState {
    /// A task is queued or running.
    Thinking,
    /// No task.
    Idle,
}

/// What the N3 guard reads from the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRuntimes {
    /// The user behind the token.
    pub current_user: String,
    /// The owner of every runtime of the workspace; `None` when a runtime names none.
    pub runtime_owners: Vec<Option<String>>,
    /// The agents with the owner of their runtime.
    pub agents: Vec<AgentRuntime>,
}

/// The chat calls of the orchestrator.
#[async_trait]
pub trait ChatPort: Send + Sync {
    /// Creates a session with `agent`, titled `title`, in `project`.
    ///
    /// # Errors
    /// [`ChatError`].
    async fn create_session(
        &self,
        agent: &RemoteId,
        title: &str,
        project: &RemoteId,
    ) -> Result<SessionInfo, ChatError>;

    /// The caller's sessions, archived ones included.
    ///
    /// # Errors
    /// [`ChatError`].
    async fn sessions(&self) -> Result<Vec<SessionInfo>, ChatError>;

    /// One page of messages: the newest without `before`, else the one `before` leads to.
    ///
    /// # Errors
    /// [`ChatError`]; [`ChatError::SessionGone`] for a missing or foreign session.
    async fn messages_page(
        &self,
        session: &RemoteId,
        before: Option<&PageToken>,
        limit: u8,
    ) -> Result<Page, ChatError>;

    /// Whether the session has a queued or running task.
    ///
    /// # Errors
    /// [`ChatError`].
    async fn pending_task(&self, session: &RemoteId) -> Result<CosState, ChatError>;

    /// Sends one human message to the session and returns the id of the message the orchestrator
    /// stored. `submission_id` must be a UUID: the same id with the same payload sends once, with
    /// another payload it is [`ChatError::Conflict`].
    ///
    /// # Errors
    /// [`ChatError`]: `SessionGone` (403, 404), `Rejected` (400), `Conflict` (409).
    async fn send(
        &self,
        session: &RemoteId,
        content: &str,
        steer: bool,
        submission_id: &str,
    ) -> Result<RemoteId, ChatError>;

    /// What the N3 guard needs: the token's user, every runtime's owner and the agents.
    ///
    /// # Errors
    /// [`ChatError`]; a partial or capped read is an error, never a short list.
    async fn workspace_runtimes(&self) -> Result<WorkspaceRuntimes, ChatError>;
}

/// A comment of an issue as the notes of the thread (part CH4) need it: with its id and the
/// comment it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteComment {
    /// The orchestrator's id of the comment.
    pub id: RemoteId,
    /// The comment this one replies to, when it is a reply.
    pub parent: Option<RemoteId>,
    /// Who wrote it, by account: the only authorship fogond trusts.
    pub author: Author,
    /// The body, as written: a header, then text.
    pub content: String,
    /// When it was written, epoch milliseconds.
    pub at: i64,
}

/// The comment calls of the thread's notes, made with the human's token.
#[async_trait]
pub trait IssueNotes: Send + Sync {
    /// Every comment of the issue, oldest first; the ones without an id are left out.
    ///
    /// # Errors
    /// Any [`OrchestratorError`].
    async fn thread_comments(
        &self,
        issue: &RemoteId,
    ) -> Result<Vec<NoteComment>, OrchestratorError>;

    /// Posts `text` as a reply under the comment `parent` of the issue and returns the comment
    /// the orchestrator stored. An empty text or one over 64 KiB is refused before any call.
    ///
    /// # Errors
    /// Any [`OrchestratorError`].
    async fn reply(
        &self,
        issue: &RemoteId,
        parent: &RemoteId,
        text: &str,
    ) -> Result<NoteComment, OrchestratorError>;
}
