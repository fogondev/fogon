//! The conversation use cases (S9, D145). A conversation is not a ticket: posting to one appends
//! to its own thread and never creates a ticket nor queues a run (the turn that answers is T5.2's).
//! Every use case takes the caller's workspace, and a conversation of another one answers as if it
//! did not exist.

use super::{ControlPlane, WorkError};
use crate::work::application::ports::ConversationFilter;
use crate::work::domain::{
    AgentName, Author, Conversation, ConversationId, ConversationMessage, NewConversationMessage,
    WorkspaceName, validate_provider_session,
};

/// What opens a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenConversation {
    /// The agent that answers; it must be in the workspace.
    pub agent: AgentName,
    /// The project it is about; none talks at the level of the workspace. The agent must be
    /// assigned to it (its default agent is assigned from the start).
    pub project: Option<String>,
    /// The title; none or blank takes the default one.
    pub title: Option<String>,
}

fn not_found(id: &ConversationId) -> WorkError {
    WorkError::NotFound {
        kind: "conversation",
        id: id.to_string(),
    }
}

impl ControlPlane {
    /// Opens a conversation in `workspace`.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the agent is not in the workspace or the project is not a
    /// project of it; [`WorkError::Conflict`] when the agent is not assigned to the project;
    /// [`WorkError::Domain`] for a bad title.
    pub async fn open_conversation(
        &self,
        workspace: &WorkspaceName,
        request: OpenConversation,
    ) -> Result<Conversation, WorkError> {
        if self.store.agent(workspace, &request.agent).await?.is_none() {
            return Err(WorkError::NotFound {
                kind: "agent",
                id: crate::shared::domain::quote(request.agent.as_str()),
            });
        }
        if let Some(name) = &request.project {
            let project = self.project_in(workspace, name).await?;
            if !self
                .store
                .agents_of_project(&project.name)
                .await?
                .contains(&request.agent)
            {
                return Err(WorkError::Conflict(format!(
                    "the agent {} is not assigned to the project {}",
                    request.agent, project.name
                )));
            }
        }
        let conversation = Conversation::open(
            ConversationId::new(self.ids.next_id()),
            workspace.clone(),
            request.agent,
            request.project,
            request.title.as_deref().unwrap_or_default(),
            self.clock.now_ms(),
        )?;
        self.store.open_conversation(&conversation).await?;
        Ok(conversation)
    }

    /// The conversations of `workspace` matching `filter`, the most recently updated first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn conversations_in(
        &self,
        workspace: &WorkspaceName,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError> {
        self.store.conversations(workspace, filter, limit).await
    }

    /// A conversation of `workspace`; one of another answers as if it did not exist.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation_in(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
    ) -> Result<Conversation, WorkError> {
        match self.store.conversation(id).await? {
            Some(found) if found.workspace == *workspace => Ok(found),
            _ => Err(not_found(id)),
        }
    }

    /// The messages of a conversation of `workspace` after `after`, in order.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation_messages_in(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError> {
        self.conversation_in(workspace, id).await?;
        self.store.conversation_messages(id, after, limit).await
    }

    /// A human message of an open conversation. It only appends to the thread: no ticket is
    /// created and no run is queued (T5.2 adds the turn).
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Domain`] for an empty or long text;
    /// [`WorkError::Conflict`] when the conversation is closed.
    pub async fn post_conversation_message(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
        text: &str,
    ) -> Result<ConversationMessage, WorkError> {
        self.conversation_in(workspace, id).await?;
        let message =
            NewConversationMessage::new(id.clone(), Author::Human, text, self.clock.now_ms())?;
        self.store.append_conversation_message(message).await
    }

    /// Records the provider session a turn started, for the next turn to resume. Only a runtime
    /// writes it (the HTTP route is runtime-only).
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Domain`] for a malformed session id;
    /// [`WorkError::Conflict`] when the conversation is closed.
    pub async fn record_provider_session(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
        session: &str,
    ) -> Result<Conversation, WorkError> {
        self.conversation_in(workspace, id).await?;
        validate_provider_session(session)?;
        self.store
            .set_conversation_session(id, session, self.clock.now_ms())
            .await
    }

    /// Closes a conversation; closing a closed one changes nothing.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn close_conversation(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
    ) -> Result<Conversation, WorkError> {
        self.conversation_in(workspace, id).await?;
        self.store.close_conversation(id, self.clock.now_ms()).await
    }
}
