//! The port the line needs: where a run's messages come from.

use async_trait::async_trait;

use super::domain::RunMessage;
use crate::factory::domain::RemoteId;

/// Why a run's messages or work directory could not be read. The orchestrator's own text is never
/// kept: it could carry anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    /// The orchestrator does not show the run (outside the workspace, a chat run, or gone).
    #[error("the orchestrator does not show this run")]
    NotFound,
    /// Any other failure: unreachable, refused, an answer over the cap or not as expected.
    #[error("the run could not be read from the orchestrator")]
    Failed,
}

/// Port to where run messages live: the orchestrator (`fogon-multica`). Read only.
#[async_trait]
pub trait RunMessageSource: Send + Sync {
    /// The messages of `run` with a sequence number greater than `after`, sorted by sequence
    /// number, each once, with only the fields a [`RunMessage`] has.
    ///
    /// # Errors
    /// [`LineError::NotFound`] when the orchestrator does not show the run; [`LineError::Failed`]
    /// for anything else.
    async fn run_messages(&self, run: &RemoteId, after: u64) -> Result<Vec<RunMessage>, LineError>;

    /// The work directory of `run`, read from the runs of `issue`; `None` when the orchestrator
    /// reports none.
    ///
    /// # Errors
    /// [`LineError::NotFound`] when the issue is gone; [`LineError::Failed`] for anything else.
    async fn run_work_dir(
        &self,
        issue: &RemoteId,
        run: &RemoteId,
    ) -> Result<Option<String>, LineError>;
}
