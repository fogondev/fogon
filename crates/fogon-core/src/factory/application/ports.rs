use crate::factory::domain::FactoryDraft;

/// Port to a Multica workspace. Legacy: only `fogon-multica` implements it, and it goes with it.
#[async_trait::async_trait]
pub trait Orchestrator: Send + Sync {
    /// Version reported by the orchestrator.
    async fn version(&self) -> Result<String, OrchestratorError>;

    /// The runtimes of the workspace.
    async fn runtimes(&self) -> Result<Vec<super::sync_port::LiveRuntime>, OrchestratorError>;
}

/// Failure talking to an orchestrator (the metrics and pass contexts still read it, until they go).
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
    /// The orchestrator answered 404 for an entity addressed by ID.
    #[error("the orchestrator has no such entity (HTTP 404)")]
    NotFound,
    /// The orchestrator refused a write (a 4xx other than 401, 403 and 404).
    #[error("the orchestrator rejected {operation} (HTTP {status})")]
    Rejected {
        /// The call, such as `PUT /api/agents/{id}`; never a body.
        operation: String,
        /// The HTTP status.
        status: u16,
    },
}

/// Port to the clock (the metrics and pass contexts, until they go). The CLI passes the system clock, tests a fixed one.
pub trait Clock: Send + Sync {
    /// The current time.
    fn now(&self) -> crate::factory::domain::Timestamp;
}

/// Port to where the configuration is stored (`factory.yaml` today).
///
/// The source knows its own location and puts it in its error messages. It reports what the
/// storage format can check (syntax, shape, types); the meaning of the values is checked by
/// `load_factory`.
pub trait FactorySource {
    /// Reads the configuration without validating its meaning.
    ///
    /// # Errors
    ///
    /// [`FactorySourceError`] when the source is missing, unreadable, too large or malformed.
    /// The error never contains a value taken from the source.
    fn load(&self) -> Result<FactoryDraft, FactorySourceError>;
}

/// Port to the process environment, where secrets live.
pub trait Environment {
    /// The value of a variable, if it is set.
    fn var(&self, name: &str) -> Option<String>;
}

/// Why a [`FactorySource`] could not produce a draft. Every message names the location of the
/// source and never a value from it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FactorySourceError {
    /// The source does not exist.
    #[error("{location} not found (pass --config <path>, or copy factory.example.yaml)")]
    NotFound {
        /// Where it was looked for.
        location: String,
    },
    /// The source exists but cannot be read.
    #[error("{location}: cannot be read: {reason}")]
    Unreadable {
        /// The source.
        location: String,
        /// Why, in words that hold no value from the source.
        reason: String,
    },
    /// The source is larger than the limit.
    #[error("{location}: larger than the limit of {limit} bytes")]
    TooLarge {
        /// The source.
        location: String,
        /// The limit, in bytes.
        limit: usize,
    },
    /// The content is not a valid configuration.
    #[error("{}", malformed_message(.location, *.line, *.column, .message))]
    Malformed {
        /// The source.
        location: String,
        /// 1-based line, when known.
        line: Option<usize>,
        /// 1-based column, when known.
        column: Option<usize>,
        /// What is wrong, without values from the source.
        message: String,
    },
}

fn malformed_message(
    location: &str,
    line: Option<usize>,
    column: Option<usize>,
    message: &str,
) -> String {
    match (line, column) {
        (Some(line), Some(column)) => format!("{location}:{line}:{column}: {message}"),
        (Some(line), None) => format!("{location}:{line}: {message}"),
        _ => format!("{location}: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{FactorySourceError, OrchestratorError};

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

    #[test]
    fn source_errors_name_the_location() {
        let malformed = |line, column| FactorySourceError::Malformed {
            location: "f.yaml".into(),
            line,
            column,
            message: "bad".into(),
        };
        assert_eq!(malformed(Some(2), Some(3)).to_string(), "f.yaml:2:3: bad");
        assert_eq!(malformed(Some(2), None).to_string(), "f.yaml:2: bad");
        assert_eq!(malformed(None, None).to_string(), "f.yaml: bad");
        assert_eq!(
            FactorySourceError::NotFound {
                location: "f.yaml".into()
            }
            .to_string(),
            "f.yaml not found (pass --config <path>, or copy factory.example.yaml)"
        );
        assert_eq!(
            FactorySourceError::Unreadable {
                location: "f.yaml".into(),
                reason: "not a regular file".into()
            }
            .to_string(),
            "f.yaml: cannot be read: not a regular file"
        );
        assert_eq!(
            FactorySourceError::TooLarge {
                location: "f.yaml".into(),
                limit: 10
            }
            .to_string(),
            "f.yaml: larger than the limit of 10 bytes"
        );
    }
}
