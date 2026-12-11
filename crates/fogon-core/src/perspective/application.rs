//! The port where skill loads are kept and tied to chats.

use async_trait::async_trait;

use super::domain::NewSkillLoad;
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, StateScope};

/// Where the loads live (the state database).
#[async_trait]
pub trait SkillStore: Send + Sync {
    /// Keeps a load. The same skill loaded again in the same task of the same project is one load.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn record_skill_load(&self, load: &NewSkillLoad) -> Result<(), StateError>;

    /// Says that `task` is a turn of the chat `session` (the orchestrator tells fogond the task of
    /// every message it accepts). Telling it again changes nothing.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn bind_chat_task(
        &self,
        scope: &StateScope,
        session: &RemoteId,
        task: &RemoteId,
    ) -> Result<(), StateError>;

    /// The skills loaded in the turns of the chat `session`, the first loaded first.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be read.
    async fn chat_skills(
        &self,
        scope: &StateScope,
        session: &RemoteId,
    ) -> Result<Vec<String>, StateError>;
}
