//! Errors on the wire: a status and a stable code, never an internal detail.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header::WWW_AUTHENTICATE};
use axum::response::{IntoResponse, Response};
use fogon_core::work::application::{AuthError, WorkError};
use fogon_core::work::domain::DomainError;
use serde_json::{Value, json};

/// A refusal ready to be sent.
#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    extra: Vec<(&'static str, Value)>,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, code: &'static str, message: &str) -> Self {
        Self {
            status,
            code,
            message: message.to_owned(),
            extra: Vec::new(),
        }
    }

    pub(crate) fn invalid(message: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    pub(crate) fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }

    pub(crate) fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "a valid bearer token is required",
        )
    }

    pub(crate) fn too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "the body is too large",
        )
    }

    pub(crate) fn protocol() -> Self {
        let mut error = Self::new(
            StatusCode::UPGRADE_REQUIRED,
            "protocol_unsupported",
            "this server speaks Fogon-Protocol 1",
        );
        error.extra = vec![("supported", json!([1]))];
        error
    }

    #[cfg(test)]
    pub(crate) fn status(&self) -> StatusCode {
        self.status
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut error = json!({"code": self.code, "message": self.message});
        for (name, value) in self.extra {
            error[name] = value;
        }
        let mut response = (self.status, Json(json!({"error": error}))).into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}

impl From<DomainError> for ApiError {
    fn from(error: DomainError) -> Self {
        let message = error.to_string();
        match error {
            DomainError::TicketTransition { .. } | DomainError::RunTransition { .. } => {
                Self::new(StatusCode::CONFLICT, "invalid_transition", &message)
            }
            DomainError::InvalidKey(_) => {
                Self::new(StatusCode::BAD_REQUEST, "invalid_key", &message)
            }
            DomainError::Unknown { .. } | DomainError::Invalid(_) => Self::invalid(&message),
            DomainError::EmptyMessage => {
                Self::new(StatusCode::BAD_REQUEST, "empty_message", &message)
            }
            DomainError::MessageTooLong => {
                Self::new(StatusCode::BAD_REQUEST, "message_too_long", &message)
            }
            DomainError::SeqGap { expected_seq } => {
                let mut gap = Self::new(StatusCode::CONFLICT, "seq_gap", &message);
                gap.extra = vec![("expected_seq", json!(expected_seq))];
                gap
            }
            DomainError::BudgetExhausted { spent, budget } => {
                let mut refused = Self::new(StatusCode::CONFLICT, "budget_exhausted", &message);
                refused.extra = vec![
                    ("spent_tokens", json!(spent)),
                    ("budget_tokens", json!(budget)),
                ];
                refused
            }
            DomainError::AgentDeleted => Self::new(StatusCode::CONFLICT, "agent_deleted", &message),
            DomainError::BatchTooLarge => {
                Self::new(StatusCode::PAYLOAD_TOO_LARGE, "batch_too_large", &message)
            }
            DomainError::EventTooLarge => {
                Self::new(StatusCode::PAYLOAD_TOO_LARGE, "event_too_large", &message)
            }
        }
    }
}

impl From<WorkError> for ApiError {
    fn from(error: WorkError) -> Self {
        match error {
            WorkError::NotFound { kind, .. } => Self::new(
                StatusCode::NOT_FOUND,
                "not_found",
                &format!("{kind} not found"),
            ),
            WorkError::Domain(error) => error.into(),
            WorkError::LeaseLost { .. } => Self::new(
                StatusCode::CONFLICT,
                "lease_lost",
                "the run is not held by this runtime",
            ),
            WorkError::Conflict(_) => Self::new(
                StatusCode::CONFLICT,
                "conflict",
                "the request conflicts with the current state",
            ),
            WorkError::Forbidden(_) => Self::new(
                StatusCode::FORBIDDEN,
                "forbidden",
                "this token cannot do that",
            ),
            WorkError::Unavailable(_) => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "the orchestrator's store is unavailable",
            ),
            WorkError::Corrupt(_) => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "the request could not be served",
            ),
        }
    }
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Unauthorized => Self::unauthorized(),
            AuthError::Forbidden => Self::new(
                StatusCode::FORBIDDEN,
                "forbidden",
                "this token cannot do that",
            ),
            AuthError::Invalid(message) => Self::invalid(&message),
            AuthError::Work(error) => error.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use fogon_core::work::domain::{RunStatus, TicketStatus};

    use super::*;

    #[test]
    fn each_failure_has_a_status_and_a_stable_code() {
        let cases: Vec<(ApiError, u16, &str)> = vec![
            (
                DomainError::SeqGap { expected_seq: 4 }.into(),
                409,
                "seq_gap",
            ),
            (
                DomainError::TicketTransition {
                    from: TicketStatus::Done,
                    to: TicketStatus::InReview,
                }
                .into(),
                409,
                "invalid_transition",
            ),
            (
                DomainError::RunTransition {
                    from: RunStatus::Queued,
                    to: RunStatus::Running,
                }
                .into(),
                409,
                "invalid_transition",
            ),
            (
                WorkError::LeaseLost { run: "r".into() }.into(),
                409,
                "lease_lost",
            ),
            (WorkError::Conflict("x".into()).into(), 409, "conflict"),
            (
                WorkError::Unavailable("db".into()).into(),
                503,
                "unavailable",
            ),
            (WorkError::Corrupt("row".into()).into(), 500, "internal"),
            (DomainError::BatchTooLarge.into(), 413, "batch_too_large"),
            (DomainError::EmptyMessage.into(), 400, "empty_message"),
            (
                DomainError::BudgetExhausted {
                    spent: 5,
                    budget: 5,
                }
                .into(),
                409,
                "budget_exhausted",
            ),
            (DomainError::AgentDeleted.into(), 409, "agent_deleted"),
            (AuthError::Forbidden.into(), 403, "forbidden"),
            (WorkError::Forbidden("x".into()).into(), 403, "forbidden"),
            (AuthError::Unauthorized.into(), 401, "unauthorized"),
        ];
        for (error, status, code) in cases {
            assert_eq!((error.status().as_u16(), error.code), (status, code));
        }
    }

    #[test]
    fn a_store_failure_never_leaks_its_text() {
        let error: ApiError =
            WorkError::Unavailable("/var/lib/secret/state.db: locked".into()).into();
        assert!(!error.message.contains("secret"));
        let error: ApiError = WorkError::Corrupt("SELECT * FROM work_runs".into()).into();
        assert!(!error.message.contains("SELECT"));
        let error: ApiError = WorkError::NotFound {
            kind: "ticket",
            id: "\"FOGO-1\"".into(),
        }
        .into();
        assert!(!error.message.contains("FOGO-1"));
    }
}
