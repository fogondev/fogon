use crate::work::application::WorkError;

/// Why a call was refused before it reached the control plane.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// No token, an unknown one, a revoked or expired one, or a registration token already used.
    /// One answer for all, so a caller learns nothing about which tokens exist.
    #[error("a valid token is required")]
    Unauthorized,
    /// The token is good but its kind cannot reach this route.
    #[error("this token cannot do that")]
    Forbidden,
    /// The request itself is not valid (a bad runtime name, no providers, a capacity of zero).
    #[error("invalid request: {0}")]
    Invalid(String),
    /// The store or the control plane refused.
    #[error(transparent)]
    Work(#[from] WorkError),
}
