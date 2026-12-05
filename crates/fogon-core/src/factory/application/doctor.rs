use super::ports::Orchestrator;

/// Result of one `doctor` check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckStatus {
    /// The check passed, with a detail for the human (for example a version).
    Passed(String),
    /// The check failed, with the reason.
    Failed(String),
}

/// One `doctor` check: what was checked and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What was checked, in a few words.
    pub name: &'static str,
    /// How it went.
    pub status: CheckStatus,
}

/// Everything `doctor` checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    /// The checks, in the order they ran.
    pub checks: Vec<Check>,
}

impl DoctorReport {
    /// Whether every check passed.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.checks
            .iter()
            .all(|check| matches!(check.status, CheckStatus::Passed(_)))
    }
}

/// Checks that Fogón can work with its orchestrator.
///
/// Today it checks that the orchestrator is reachable and accepts the
/// credentials; runtimes, CLI logins and repo access come with their adapters.
pub async fn run_doctor(orchestrator: &dyn Orchestrator) -> DoctorReport {
    let status = match orchestrator.version().await {
        Ok(version) => CheckStatus::Passed(format!("version {version}")),
        Err(error) => CheckStatus::Failed(error.to_string()),
    };
    DoctorReport {
        checks: vec![Check {
            name: "orchestrator connection",
            status,
        }],
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;
    use crate::factory::application::OrchestratorError;

    struct FakeOrchestrator(Result<String, OrchestratorError>);

    #[async_trait]
    impl Orchestrator for FakeOrchestrator {
        async fn version(&self) -> Result<String, OrchestratorError> {
            self.0.clone()
        }
    }

    #[tokio::test]
    async fn a_reachable_orchestrator_is_healthy_and_reports_its_version() {
        let report = run_doctor(&FakeOrchestrator(Ok("0.11.1".into()))).await;

        assert!(report.is_healthy());
        assert_eq!(
            report.checks,
            vec![Check {
                name: "orchestrator connection",
                status: CheckStatus::Passed("version 0.11.1".into()),
            }]
        );
    }

    #[tokio::test]
    async fn an_unreachable_orchestrator_fails_with_the_reason() {
        let fake = FakeOrchestrator(Err(OrchestratorError::Unreachable("timeout".into())));
        let report = run_doctor(&fake).await;

        assert!(!report.is_healthy());
        assert_eq!(
            report.checks[0].status,
            CheckStatus::Failed("orchestrator unreachable: timeout".into())
        );
    }

    #[tokio::test]
    async fn new_error_variants_fail_the_check_with_their_message() {
        let not_found = OrchestratorError::WorkspaceNotFound("acme".into());
        let report = run_doctor(&FakeOrchestrator(Err(not_found))).await;
        assert_eq!(
            report.checks[0].status,
            CheckStatus::Failed(
                "workspace 'acme' not found, or the account is not a member of it".into()
            )
        );

        let unexpected =
            OrchestratorError::UnexpectedResponse("GET /api/config returned HTTP 502".into());
        let report = run_doctor(&FakeOrchestrator(Err(unexpected))).await;
        assert_eq!(
            report.checks[0].status,
            CheckStatus::Failed(
                "unexpected response from the orchestrator: GET /api/config returned HTTP 502"
                    .into()
            )
        );
    }

    #[tokio::test]
    async fn rejected_credentials_fail_the_check() {
        let report = run_doctor(&FakeOrchestrator(Err(OrchestratorError::Unauthorized))).await;

        assert!(!report.is_healthy());
        assert_eq!(
            report.checks[0].status,
            CheckStatus::Failed("the orchestrator rejected the credentials".into())
        );
    }
}
