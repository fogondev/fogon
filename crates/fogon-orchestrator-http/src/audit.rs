//! The audit trail of the API (S3): one layer records every state-changing request, so a new
//! route is audited without anybody remembering to. The layer sees the path, the method and the
//! status; who asked comes from [`Caller`](crate::caller::Caller), which fills an [`AuditSlot`]
//! the layer put in the request. It never reads a body: the subject is the path's values or a
//! value a handler validated and hands over.

use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State};
use axum::http::Method;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use fogon_core::work::application::{Actor, AuditEntry, AuditOutcome, Principal};
use fogon_core::work::domain::WorkspaceName;

use crate::server::Shared;

/// The longest subject kept: a path value is the caller's text.
const SUBJECT_MAX: usize = 128;

/// The writes of a runtime's own protocol, which are not audited: a runtime heartbeating,
/// claiming and streaming events is working, not changing anything anybody answers for.
const UNAUDITED: [(&str, &str); 6] = [
    ("POST", "/v1/runtime/claim"),
    ("POST", "/v1/runtime/heartbeat"),
    ("POST", "/v1/runs/{run}/start"),
    ("POST", "/v1/runs/{run}/events"),
    ("POST", "/v1/runs/{run}/tools/{tool}"),
    ("POST", "/v1/runs/{run}/complete"),
];

/// The stable action of each write, by method and route (with the workspace prefix left out).
const ACTIONS: [(&str, &str, &str); 30] = [
    ("POST", "/v1/workspaces", "workspace.create"),
    ("PATCH", "/v1/workspaces/{ws}", "workspace.prefix"),
    ("POST", "/v1/workspace-tickets", "workspace_ticket.create"),
    (
        "PATCH",
        "/v1/workspace-tickets/{key}",
        "workspace_ticket.move",
    ),
    ("PUT", "/v1/projects/{project}", "project.apply"),
    ("POST", "/v1/projects/{project}/tickets", "ticket.create"),
    ("POST", "/v1/projects/{project}/messages", "thread.start"),
    ("PATCH", "/v1/tickets/{key}", "ticket.move"),
    ("POST", "/v1/tickets/{key}/messages", "ticket.message"),
    ("POST", "/v1/tickets/{key}/cancel", "ticket.cancel"),
    ("PUT", "/v1/tickets/{key}/agent", "ticket.agent"),
    ("POST", "/v1/agents", "agent.create"),
    ("PUT", "/v1/agents/{agent}", "agent.edit"),
    ("DELETE", "/v1/agents/{agent}", "agent.delete"),
    (
        "PUT",
        "/v1/projects/{project}/agents/{agent}",
        "agent.assign",
    ),
    (
        "DELETE",
        "/v1/projects/{project}/agents/{agent}",
        "agent.unassign",
    ),
    (
        "PUT",
        "/v1/projects/{project}/default-agent",
        "agent.default",
    ),
    ("PUT", "/v1/secrets/{scope}/{name}", "secret.put"),
    ("DELETE", "/v1/secrets/{scope}/{name}", "secret.delete"),
    ("POST", "/v1/conversations", "conversation.open"),
    (
        "POST",
        "/v1/conversations/{conversation}/messages",
        "conversation.message",
    ),
    (
        "POST",
        "/v1/conversations/{conversation}/close",
        "conversation.close",
    ),
    (
        "POST",
        "/v1/conversations/{conversation}/proposals/{proposal}/confirm",
        "conversation.proposal_confirm",
    ),
    (
        "POST",
        "/v1/conversations/{conversation}/proposals/{proposal}/reject",
        "conversation.proposal_reject",
    ),
    ("PUT", "/v1/triggers/{name}", "trigger.apply"),
    ("DELETE", "/v1/triggers/{name}", "trigger.delete"),
    ("POST", "/v1/triggers/{name}/secret", "trigger.rotate"),
    ("POST", "/v1/tokens", "token.create"),
    ("DELETE", "/v1/tokens/{id}", "token.revoke"),
    ("DELETE", "/v1/runtimes/{runtime}", "runtime.revoke"),
];

/// The writes with their own name apart from the table: registration tokens and the runtime's own
/// three (registering, giving its key, leaving).
const MORE_ACTIONS: [(&str, &str, &str); 4] = [
    ("PUT", "/v1/runtime/key", "runtime.key"),
    ("POST", "/v1/runtimes/tokens", "runtime_token.create"),
    ("POST", "/v1/runtimes/register", "runtime.register"),
    ("DELETE", "/v1/runtime", "runtime.deregister"),
];

/// The actions of the orchestrator itself, kept in no workspace: only the operator reads them.
const OPERATOR_LEVEL: [&str; 1] = ["workspace.create"];

#[derive(Default)]
struct Pending {
    actor: Option<Actor>,
    workspace: Option<WorkspaceName>,
    subject: Option<String>,
}

/// What a request tells the layer while it runs: who asked, in which workspace, and on what.
#[derive(Clone, Default)]
pub(crate) struct AuditSlot(Arc<Mutex<Pending>>);

impl AuditSlot {
    fn with<R>(&self, change: impl FnOnce(&mut Pending) -> R) -> R {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Who asks (known as soon as the token is, so a refused request is attributed too).
    pub(crate) fn identify(&self, principal: &Principal) {
        self.with(|pending| {
            pending.actor = Some(principal.actor());
            pending.workspace = principal.workspace().cloned();
        });
    }

    /// The workspace the route resolved to.
    pub(crate) fn scoped(&self, workspace: &WorkspaceName) {
        self.with(|pending| pending.workspace = Some(workspace.clone()));
    }

    /// What the request acted on, when the path does not say (an agent created, a token issued).
    /// Only a value the handler validated: never a body's text.
    pub(crate) fn subject(&self, subject: &str) {
        self.with(|pending| pending.subject = Some(subject.to_owned()));
    }
}

impl<S: Send + Sync> FromRequestParts<S> for AuditSlot {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        // Without the layer (a router in a test) the slot is a detached one.
        std::future::ready(Ok(parts
            .extensions
            .get::<Self>()
            .cloned()
            .unwrap_or_default()))
    }
}

/// `/v1/workspaces/{ws}/x` is `/v1/x`: the same route in its namespaced form.
fn unscoped(template: &str) -> String {
    template
        .strip_prefix("/v1/workspaces/{ws}")
        .filter(|rest| !rest.is_empty())
        .map_or_else(|| template.to_owned(), |rest| format!("/v1{rest}"))
}

/// The action of a write; a route nobody named is still recorded, as `unmapped:`.
fn action_of(method: &Method, template: &str) -> String {
    let route = unscoped(template);
    ACTIONS
        .iter()
        .chain(MORE_ACTIONS.iter())
        .find(|(m, path, _)| *m == method.as_str() && *path == route)
        .map_or_else(
            || format!("unmapped:{method} {route}"),
            |(_, _, action)| (*action).to_owned(),
        )
}

fn is_write(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn clipped(text: &str) -> String {
    text.chars().take(SUBJECT_MAX).collect()
}

/// The layer: runs the request, then records it when it is a write of a caller that identified.
pub(crate) async fn record(
    State(shared): State<Arc<Shared>>,
    mut request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let template = request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_owned());
    let audited = is_write(&method)
        && template.as_deref().is_some_and(|template| {
            !UNAUDITED
                .iter()
                .any(|(m, path)| *m == method.as_str() && *path == template)
        });
    if !audited {
        return next.run(request).await;
    }
    let slot = AuditSlot::default();
    request.extensions_mut().insert(slot.clone());
    // The path's values, with the workspace segment left out: the subject unless a handler says.
    let (mut parts, body) = request.into_parts();
    let from_path = RawPathParams::from_request_parts(&mut parts, &())
        .await
        .map_or_default(|params| {
            params
                .iter()
                .filter(|(key, _)| *key != "ws")
                .map(|(_, value)| value.to_owned())
                .collect::<Vec<_>>()
                .join("/")
        });
    let request = Request::from_parts(parts, body);
    let response = next.run(request).await;
    let status = response.status().as_u16();
    let (actor, workspace, subject) = slot.with(|pending| {
        (
            pending.actor.take(),
            pending.workspace.take(),
            pending.subject.take(),
        )
    });
    // Without an actor the request never got past its token: nothing to attribute.
    if let (Some(actor), Some(template)) = (actor, template) {
        let action = action_of(&method, &template);
        let workspace = workspace.filter(|_| !OPERATOR_LEVEL.contains(&action.as_str()));
        let entry = AuditEntry {
            id: 0,
            at: shared.auth.now_ms(),
            workspace,
            actor,
            action,
            subject: clipped(&subject.unwrap_or(from_path)),
            outcome: AuditOutcome::of_status(status),
        };
        // The trail must never turn an answered request into an error: a failed append is lost.
        let _ = shared.audit.append(&entry).await;
    }
    response
}
