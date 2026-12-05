use async_trait::async_trait;

/// Port to the orchestrator that runs the brigade (D5): issues, agents and
/// their states. Multica is one implementation (`fogon-multica`).
///
/// Methods are added as the use cases need them.
#[async_trait]
pub trait Orchestrator: Send + Sync {
    /// Version reported by the orchestrator. Also proves that it is
    /// reachable and that the credentials are valid.
    async fn version(&self) -> Result<String, OrchestratorError>;
}

/// Failure talking to the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OrchestratorError {
    /// The orchestrator could not be reached.
    #[error("orchestrator unreachable: {0}")]
    Unreachable(String),
    /// The orchestrator rejected the credentials.
    #[error("the orchestrator rejected the credentials")]
    Unauthorized,
}
