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
    /// The credentials are valid, but the account is not a member of the
    /// configured workspace (or the workspace does not exist).
    #[error("workspace '{0}' not found, or the account is not a member of it")]
    WorkspaceNotFound(String),
    /// The orchestrator answered something Fogón does not understand.
    #[error("unexpected response from the orchestrator: {0}")]
    UnexpectedResponse(String),
}

#[cfg(test)]
mod tests {
    use super::OrchestratorError;

    #[test]
    fn new_errors_display_the_documented_messages() {
        assert_eq!(
            OrchestratorError::WorkspaceNotFound("acme".into()).to_string(),
            "workspace 'acme' not found, or the account is not a member of it"
        );
        assert_eq!(
            OrchestratorError::UnexpectedResponse("GET /api/config returned HTTP 502".into())
                .to_string(),
            "unexpected response from the orchestrator: GET /api/config returned HTTP 502"
        );
    }
}
