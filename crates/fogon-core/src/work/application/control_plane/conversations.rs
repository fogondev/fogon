//! The conversation use cases (S9, D145). A conversation is not a ticket: posting to one appends
//! to its own thread, never creates a ticket and queues a turn that answers (see `turns`).
//! Every use case takes the caller's workspace, and a conversation of another one answers as if it
//! did not exist.

use super::{ControlPlane, WorkError};
use crate::work::application::ports::ConversationFilter;
use crate::work::domain::{
    AgentName, Author, Conversation, ConversationId, ConversationMessage, ConversationStatus,
    DomainError, NewConversationMessage, WorkspaceName, validate_provider_session,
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
        self.with_budget(conversation).await
    }

    /// The conversation with what its turns spent and what it may spend (T5.3): the tokens
    /// (input plus output; the provider's cache is not the person's to count) of every turn, and
    /// the `talk.budget_tokens` of its agent or the default. A store keeps neither.
    pub(super) async fn with_budget(
        &self,
        mut conversation: Conversation,
    ) -> Result<Conversation, WorkError> {
        let agent = self
            .store
            .agent(&conversation.workspace, &conversation.agent)
            .await?;
        conversation.budget_tokens = agent
            .map_or(crate::work::domain::DEFAULT_TALK_BUDGET_TOKENS, |agent| {
                agent.talk_settings.budget()
            });
        conversation.spent_tokens = self
            .store
            .turns_of(&conversation.id)
            .await?
            .iter()
            .map(|turn| {
                turn.usage
                    .input_tokens
                    .saturating_add(turn.usage.output_tokens)
            })
            .fold(0, u64::saturating_add);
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
        let mut found = Vec::new();
        for conversation in self.store.conversations(workspace, filter, limit).await? {
            found.push(self.with_budget(conversation).await?);
        }
        Ok(found)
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
            Some(found) if found.workspace == *workspace => self.with_budget(found).await,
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

    /// A human message of an open conversation. It appends to the thread and queues the turn that
    /// answers it, unless a turn of the conversation is already queued or running: that one, or
    /// the next, picks the message up. No ticket is created.
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Domain`] for an empty or long text;
    /// [`DomainError::AgentDeleted`] when its agent was deleted (D152);
    /// [`WorkError::Conflict`] when the conversation is closed, or is about a whole workspace:
    /// a turn works in a project's checkout, so such a conversation takes no message yet (T7.3);
    /// [`DomainError::BudgetExhausted`] when its turns have spent the token budget: the message
    /// is not stored and no turn is queued, so no work starts without budget.
    pub async fn post_conversation_message(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
        text: &str,
    ) -> Result<ConversationMessage, WorkError> {
        let conversation = self.conversation_in(workspace, id).await?;
        // D152: the history of a deleted agent's conversation stays readable and takes nothing.
        if conversation.agent_deleted {
            return Err(DomainError::AgentDeleted.into());
        }
        let message =
            NewConversationMessage::new(id.clone(), Author::Human, text, self.clock.now_ms())?;
        if conversation.status == ConversationStatus::Open && conversation.project.is_none() {
            return Err(WorkError::Conflict(
                "a conversation of the whole workspace cannot take turns yet: open it about a project"
                    .to_owned(),
            ));
        }
        if conversation.status == ConversationStatus::Open && conversation.budget_spent() {
            return Err(DomainError::BudgetExhausted {
                spent: conversation.spent_tokens,
                budget: conversation.budget_tokens,
            }
            .into());
        }
        let message = self.store.append_conversation_message(message).await?;
        self.queue_turn_for(&conversation).await?;
        Ok(message)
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
        let closed = self
            .store
            .close_conversation(id, self.clock.now_ms())
            .await?;
        self.cancel_turns_of(id).await?;
        self.with_budget(closed).await
    }

    /// The turns of a conversation of `workspace`, oldest first.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation_turns_in(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
    ) -> Result<Vec<crate::work::domain::Run>, WorkError> {
        self.conversation_in(workspace, id).await?;
        self.store.turns_of(id).await
    }
}
