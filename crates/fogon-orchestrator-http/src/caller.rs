//! Who is calling and in which protocol: the checks every route runs before its handler.

use std::marker::PhantomData;
use std::sync::Arc;

use axum::extract::{FromRequestParts, RawPathParams, Request};
use axum::http::HeaderMap;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::request::Parts;
use fogon_core::work::application::{Access, Principal, authorize_in};
use fogon_core::work::domain::WorkspaceName;
use serde::de::DeserializeOwned;

use crate::audit::AuditSlot;
use crate::error::ApiError;
use crate::server::Shared;

/// The wire protocol this server speaks.
pub(crate) const PROTOCOL: &str = "1";

/// What a route asks of its caller.
pub(crate) trait Role: Send + Sync + 'static {
    const ACCESS: Access;
    /// Whether the `Fogon-Protocol` header is required (the runtime routes) or only checked when
    /// present.
    const NEEDS_PROTOCOL: bool;
}

macro_rules! role {
    ($name:ident, $access:expr, $protocol:expr) => {
        pub(crate) struct $name;
        impl Role for $name {
            const ACCESS: Access = $access;
            const NEEDS_PROTOCOL: bool = $protocol;
        }
    };
}

role!(AsRuntime, Access::Runtime, true);
role!(AsUser, Access::User, false);
role!(AsAdmin, Access::Admin, false);

/// A caller that passed the protocol, the token and the scope of its route.
pub(crate) struct Caller<R: Role> {
    pub(crate) principal: Principal,
    /// The scope of the route (D140): the workspace its path names (`/v1/workspaces/{ws}/…`), or
    /// the principal's own for the alias paths (`default` for the operator, who has none).
    pub(crate) workspace: WorkspaceName,
    audit: AuditSlot,
    role: PhantomData<R>,
}

impl<R: Role> Caller<R> {
    /// Names what this request acts on in the audit trail, for a write whose path does not say
    /// (an agent just created). Only a value the handler validated.
    pub(crate) fn audit_subject(&self, subject: &str) {
        self.audit.subject(subject);
    }

    /// The runtime's id and name (a runtime route's caller always is one).
    pub(crate) fn runtime(&self) -> Result<(&str, &str), ApiError> {
        match &self.principal {
            Principal::Runtime {
                runtime_id, name, ..
            } => Ok((runtime_id, name)),
            _ => Err(ApiError::unauthorized()),
        }
    }
}

pub(crate) fn check_protocol(headers: &HeaderMap, required: bool) -> Result<(), ApiError> {
    match headers.get("fogon-protocol").map(|value| value.to_str()) {
        Some(Ok(PROTOCOL)) => Ok(()),
        None if !required => Ok(()),
        _ => Err(ApiError::protocol()),
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then_some(token)
}

impl<R: Role> FromRequestParts<Arc<Shared>> for Caller<R> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<Shared>) -> Result<Self, ApiError> {
        check_protocol(&parts.headers, R::NEEDS_PROTOCOL)?;
        let secret = bearer(&parts.headers).ok_or_else(ApiError::unauthorized)?;
        let principal = state.auth.authenticate(secret).await?;
        // Known before anything can refuse the request, so a refusal is attributed.
        let audit = AuditSlot::from_request_parts(parts, state)
            .await
            .unwrap_or_default();
        audit.identify(&principal);
        let workspace = scope(parts, state, &principal).await?;
        audit.scoped(&workspace);
        authorize_in(&principal, R::ACCESS, &workspace)?;
        Ok(Self {
            principal,
            workspace,
            audit,
            role: PhantomData,
        })
    }
}

/// The path parameter that names a workspace.
const WORKSPACE_PARAM: &str = "ws";

/// The workspace a route works in, resolved once for every handler. A path that names none is the
/// alias of the caller's own workspace. A path that names one is reachable by a member of it and by
/// the operator, when it exists; for anybody else it answers 404, exactly as an unknown one does,
/// so no caller learns which other workspaces exist.
async fn scope(
    parts: &mut Parts,
    state: &Arc<Shared>,
    principal: &Principal,
) -> Result<WorkspaceName, ApiError> {
    let named = RawPathParams::from_request_parts(parts, state)
        .await
        .ok()
        .and_then(|params| {
            params
                .iter()
                .find(|(key, _)| *key == WORKSPACE_PARAM)
                .map(|(_, value)| value.to_owned())
        });
    let Some(named) = named else {
        return Ok(principal.workspace_or_default());
    };
    let workspace = WorkspaceName::new(&named).map_err(|_| ApiError::not_found())?;
    match principal.workspace() {
        Some(own) if *own == workspace => Ok(workspace),
        Some(_) => Err(ApiError::not_found()),
        None => match state.plane.workspace(&workspace).await? {
            Some(_) => Ok(workspace),
            None => Err(ApiError::not_found()),
        },
    }
}

/// Reads a JSON body of at most `limit` bytes.
pub(crate) async fn json_body<T: DeserializeOwned>(
    request: Request,
    limit: usize,
) -> Result<T, ApiError> {
    let json = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(';').next().map(str::trim) == Some("application/json"));
    if !json {
        return Err(ApiError::new(
            axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "the body must be application/json",
        ));
    }
    let declared = request
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok());
    if declared.is_some_and(|length| length > limit) {
        return Err(ApiError::too_large());
    }
    let bytes = axum::body::to_bytes(request.into_body(), limit)
        .await
        .map_err(|_| ApiError::too_large())?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::invalid("the body is not the JSON this route takes"))
}

/// A query string that fails with the stable JSON error, never serde's text.
pub(crate) struct Q<T>(pub(crate) T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Q<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        axum::extract::Query::<T>::from_request_parts(parts, state)
            .await
            .map(|axum::extract::Query(value)| Self(value))
            .map_err(|_| ApiError::invalid("a query value is not valid"))
    }
}

/// A path value that fails with the stable JSON error, never axum's text. The workspace segment
/// of a namespaced path is not one of its values: [`Caller`] reads it.
pub(crate) struct P<T>(pub(crate) T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for P<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        use serde::de::value::{Error, SeqDeserializer, StrDeserializer};

        let invalid = || ApiError::invalid("a path value is not valid");
        let params = RawPathParams::from_request_parts(parts, state)
            .await
            .map_err(|_| invalid())?;
        let values: Vec<&str> = params
            .iter()
            .filter(|(key, _)| *key != WORKSPACE_PARAM)
            .map(|(_, value)| value)
            .collect();
        let value = match values.as_slice() {
            [one] => T::deserialize(StrDeserializer::<Error>::new(one)),
            many => T::deserialize(SeqDeserializer::<_, Error>::new(
                many.iter()
                    .copied()
                    .map(serde::de::IntoDeserializer::into_deserializer),
            )),
        };
        value.map(Self).map_err(|_| invalid())
    }
}
