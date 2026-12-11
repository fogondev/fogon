//! The chat calls of the Multica REST API (`multica.yaml` 1.6.1, `sendChatMessage` included), as the
//! [`ChatPort`].
//!
//! The answers are read capped and only the fields fogond uses are kept. An error never carries
//! text from Multica: a failure is its kind (and the status in the callers' own terms) only.

use async_trait::async_trait;
use fogon_core::chat::application::{
    Accepted, AgentState, ChatError, ChatPort, Page, PageToken, PendingTask, SessionInfo,
    WorkspaceRuntimes,
};
use fogon_core::chat::domain::{AgentRuntime, RemoteMessage, RemoteRole};
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::shared::domain::parse_rfc3339;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

use super::MulticaOrchestrator;

/// Caps of the answers: a page of messages, the session list, anything else.
const PAGE_CAP: usize = 4 * 1024 * 1024;
const SESSIONS_CAP: usize = 1024 * 1024;
const SMALL_CAP: usize = 256 * 1024;

/// `[A-Za-z0-9-]{1,64}`: what an id may hold to be put in a path or named in the thread.
fn plain_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A UUID in its text form.
fn is_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

#[derive(Deserialize)]
struct WireSession {
    id: String,
    agent_id: String,
    created_at: String,
    status: Option<String>,
    creator_id: Option<String>,
}

impl WireSession {
    fn into_info(self) -> Option<SessionInfo> {
        Some(SessionInfo {
            id: RemoteId::new(self.id).ok()?,
            agent: RemoteId::new(self.agent_id).ok()?,
            created_at: parse_rfc3339(&self.created_at)?,
            active: self.status.as_deref() == Some("active"),
            creator: self.creator_id,
        })
    }
}

#[derive(Deserialize)]
struct WireChip {
    label: Option<String>,
}

#[derive(Deserialize)]
struct WireMessage {
    id: String,
    role: String,
    content: Option<String>,
    quick_actions: Option<Vec<WireChip>>,
    failure_reason: Option<String>,
    created_at: String,
}

impl WireMessage {
    /// `None` when the message cannot be ordered or named: it is dropped.
    fn into_message(self) -> Option<RemoteMessage> {
        if !is_uuid(&self.id) {
            return None;
        }
        Some(RemoteMessage {
            role: match self.role.as_str() {
                "user" => RemoteRole::User,
                "assistant" => RemoteRole::Assistant,
                _ => RemoteRole::Other,
            },
            content: self.content.unwrap_or_default(),
            quick_actions: self
                .quick_actions
                .unwrap_or_default()
                .into_iter()
                .filter_map(|chip| chip.label)
                .collect(),
            failure_reason: self.failure_reason,
            created_at: parse_rfc3339(&self.created_at)?,
            id: self.id,
        })
    }
}

#[derive(Deserialize)]
struct WireCursor {
    created_at: String,
    id: String,
}

#[derive(Deserialize)]
struct WirePage {
    messages: Vec<WireMessage>,
    has_more: Option<bool>,
    next_cursor: Option<WireCursor>,
}

#[derive(Deserialize)]
struct WireAcceptance {
    message_id: String,
    task_id: Option<String>,
}

#[derive(Deserialize)]
struct WireTask {
    task_id: Option<String>,
    status: Option<String>,
}

impl MulticaOrchestrator {
    /// One request of the chat API: the status and the capped body.
    async fn chat_call(
        &self,
        method: Method,
        url: Url,
        body: Option<Vec<u8>>,
        cap: usize,
    ) -> Result<(StatusCode, Vec<u8>), ChatError> {
        let mut request = self
            .client
            .request(method, url)
            .header(AUTHORIZATION, self.authorization.clone())
            .header(
                self.workspace_header_name.clone(),
                self.workspace_header.clone(),
            );
        if let Some(body) = body {
            request = request.header(CONTENT_TYPE, "application/json").body(body);
        }
        let response = request.send().await.map_err(|_| ChatError::Unavailable)?;
        let status = response.status();
        let body = self
            .read_capped(response, "chat call", cap)
            .await
            .map_err(|_| ChatError::Unavailable)?;
        Ok((status, body))
    }

    fn chat_url(&self, path: &str) -> Result<Url, ChatError> {
        Url::parse(&format!("{}{path}", self.base_url)).map_err(|_| ChatError::Unavailable)
    }

    /// The path of a session; an id that is not plain is a session that does not exist.
    fn session_path(session: &RemoteId, tail: &str) -> Result<String, ChatError> {
        if !plain_id(session.as_str()) {
            return Err(ChatError::SessionGone);
        }
        Ok(format!("/api/chat/sessions/{}{tail}", session.as_str()))
    }
}

/// Maps the status of a read of a session's path.
fn session_status(status: StatusCode) -> Result<(), ChatError> {
    match status {
        StatusCode::OK => Ok(()),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Err(ChatError::SessionGone),
        StatusCode::UNAUTHORIZED => Err(ChatError::Unauthorized),
        _ => Err(ChatError::Unavailable),
    }
}

fn decode<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, ChatError> {
    serde_json::from_slice(body).map_err(|_| ChatError::Unavailable)
}

#[async_trait]
impl ChatPort for MulticaOrchestrator {
    async fn create_session(
        &self,
        agent: &RemoteId,
        title: &str,
        project: &RemoteId,
    ) -> Result<SessionInfo, ChatError> {
        let body = json!({
            "agent_id": agent.as_str(),
            "title": title,
            "project_id": project.as_str(),
        });
        let bytes = serde_json::to_vec(&body).map_err(|_| ChatError::Unavailable)?;
        let url = self.chat_url("/api/chat/sessions")?;
        let (status, body) = self
            .chat_call(Method::POST, url, Some(bytes), SMALL_CAP)
            .await?;
        match status {
            StatusCode::CREATED | StatusCode::OK => decode::<WireSession>(&body)?
                .into_info()
                .ok_or(ChatError::Unavailable),
            StatusCode::BAD_REQUEST | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
                Err(ChatError::Rejected)
            }
            StatusCode::UNAUTHORIZED => Err(ChatError::Unauthorized),
            _ => Err(ChatError::Unavailable),
        }
    }

    async fn sessions(&self) -> Result<Vec<SessionInfo>, ChatError> {
        let mut url = self.chat_url("/api/chat/sessions")?;
        url.query_pairs_mut().append_pair("status", "all");
        let (status, body) = self.chat_call(Method::GET, url, None, SESSIONS_CAP).await?;
        match status {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED => return Err(ChatError::Unauthorized),
            _ => return Err(ChatError::Unavailable),
        }
        Ok(decode::<Vec<WireSession>>(&body)?
            .into_iter()
            .filter_map(WireSession::into_info)
            .collect())
    }

    async fn messages_page(
        &self,
        session: &RemoteId,
        before: Option<&PageToken>,
        limit: u8,
    ) -> Result<Page, ChatError> {
        let mut url = self.chat_url(&Self::session_path(session, "/messages/page")?)?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("limit", &limit.clamp(1, 100).to_string());
            if let Some(PageToken(token)) = before {
                let (created_at, id) = token.split_once('|').ok_or(ChatError::Unavailable)?;
                query.append_pair("before_created_at", created_at);
                query.append_pair("before_id", id);
            }
        }
        let (status, body) = self.chat_call(Method::GET, url, None, PAGE_CAP).await?;
        session_status(status)?;
        let page: WirePage = decode(&body)?;
        let older = match (page.has_more, page.next_cursor) {
            (Some(true), Some(cursor)) => {
                Some(PageToken(format!("{}|{}", cursor.created_at, cursor.id)))
            }
            _ => None,
        };
        Ok(Page {
            messages: page
                .messages
                .into_iter()
                .filter_map(WireMessage::into_message)
                .collect(),
            older,
        })
    }

    async fn pending_task(&self, session: &RemoteId) -> Result<PendingTask, ChatError> {
        let url = self.chat_url(&Self::session_path(session, "/pending-task")?)?;
        let (status, body) = self.chat_call(Method::GET, url, None, SMALL_CAP).await?;
        session_status(status)?;
        let task: Option<WireTask> = decode(&body)?;
        Ok(match task {
            Some(WireTask {
                task_id: Some(task),
                status: Some(_),
            }) => PendingTask {
                state: AgentState::Thinking,
                task: RemoteId::new(task).ok(),
            },
            _ => PendingTask {
                state: AgentState::Idle,
                task: None,
            },
        })
    }

    /// `sendChatMessage`: `{content, steer, submission_id}` (never `attachment_ids`). Only the
    /// acceptance's `message_id` is read. 400 is the request's own fault (an archived session,
    /// an empty content), 403 and 404 a session that is not ours, 409 a refusal by state or a
    /// `submission_id` that came with another payload.
    async fn send(
        &self,
        session: &RemoteId,
        content: &str,
        steer: bool,
        submission_id: &str,
    ) -> Result<Accepted, ChatError> {
        if !is_uuid(submission_id) {
            return Err(ChatError::Rejected);
        }
        let url = self.chat_url(&Self::session_path(session, "/messages")?)?;
        let body = json!({"content": content, "steer": steer, "submission_id": submission_id});
        let bytes = serde_json::to_vec(&body).map_err(|_| ChatError::Unavailable)?;
        let (status, body) = self
            .chat_call(Method::POST, url, Some(bytes), SMALL_CAP)
            .await?;
        match status {
            StatusCode::CREATED | StatusCode::OK => {
                let acceptance: WireAcceptance = decode(&body)?;
                if !is_uuid(&acceptance.message_id) {
                    return Err(ChatError::Unavailable);
                }
                Ok(Accepted {
                    message: RemoteId::new(acceptance.message_id)
                        .map_err(|_| ChatError::Unavailable)?,
                    task: acceptance.task_id.and_then(|task| RemoteId::new(task).ok()),
                })
            }
            StatusCode::BAD_REQUEST => Err(ChatError::Rejected),
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Err(ChatError::SessionGone),
            StatusCode::CONFLICT => Err(ChatError::Conflict),
            StatusCode::UNAUTHORIZED => Err(ChatError::Unauthorized),
            _ => Err(ChatError::Unavailable),
        }
    }

    /// The N3 guard's reads (confirmed against Multica's source at `e1fe10d66`): `GET /api/me` for
    /// the token's user, `GET /api/runtimes` for every runtime's `owner_id`, `GET /api/agents` for
    /// each agent's `runtime_id`. A read over its cap is an error, never a short list.
    async fn workspace_runtimes(&self) -> Result<WorkspaceRuntimes, ChatError> {
        let me: WireUser = self.guard_read("/api/me", SMALL_CAP).await?;
        let runtimes: Vec<WireRuntime> = self.guard_read("/api/runtimes", SESSIONS_CAP).await?;
        let agents: Vec<WireAgent> = self.guard_read("/api/agents", AGENTS_CAP).await?;
        let owner_of = |runtime: &str| {
            runtimes
                .iter()
                .find(|row| row.id == runtime)
                .and_then(|row| row.owner_id.clone())
        };
        Ok(WorkspaceRuntimes {
            current_user: me.id,
            runtime_owners: runtimes.iter().map(|row| row.owner_id.clone()).collect(),
            agents: agents
                .iter()
                .filter(|agent| agent.archived_at.is_none())
                .map(|agent| AgentRuntime {
                    name: agent.name.clone(),
                    runtime_owner: owner_of(&agent.runtime_id),
                })
                .collect(),
        })
    }
}

/// The agent list carries the agents' full instructions: the same cap as the sync read.
const AGENTS_CAP: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct WireUser {
    id: String,
}

#[derive(Deserialize)]
struct WireRuntime {
    id: String,
    owner_id: Option<String>,
}

#[derive(Deserialize)]
struct WireAgent {
    name: String,
    runtime_id: String,
    archived_at: Option<String>,
}

impl MulticaOrchestrator {
    async fn guard_read<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        cap: usize,
    ) -> Result<T, ChatError> {
        let sent = self
            .call(Method::GET, path, path, None)
            .await
            .map_err(|error| match error {
                OrchestratorError::Unauthorized => ChatError::Unauthorized,
                _ => ChatError::Unavailable,
            })?;
        self.read(sent, cap)
            .await
            .map_err(|_| ChatError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_uuid, plain_id};

    #[test]
    fn ids_are_checked_before_they_reach_a_path_or_the_thread() {
        assert!(is_uuid("0190f2a4-1b2c-7d3e-8f40-0123456789ab"));
        assert!(!is_uuid("0190f2a4-1b2c-7d3e-8f40-0123456789a"));
        assert!(!is_uuid("zzzzzzzz-1b2c-7d3e-8f40-0123456789ab"));
        assert!(plain_id("abc-123"));
        assert!(!plain_id("../etc"));
        assert!(!plain_id(""));
        assert!(!plain_id(&"a".repeat(65)));
    }
}
