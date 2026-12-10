//! [`MoveSource`] over the Multica REST API, coded against contract 1.9.0: what the guard reads
//! with a run's task token before it lets a status move through (FOGO-172).
//!
//! The issue is read by key or UUID, the status history from the timeline with the actor of every
//! `status_changed` activity. A timeline cut on activities is reported as `truncated`; a timeline
//! with no actor on any status change is an error (N9): there is no fallback.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::shared::domain::parse_rfc3339;
use fogon_core::workflow::application::{IssueThreads, MoveSource};
use fogon_core::workflow::domain::transitions::{Activity, History, MoveIssue};
use fogon_core::workflow::domain::{Author, AuthorKind, IssueThread};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use crate::gate::rejects_of;
use crate::sync::{unexpected, uuid_text};
use crate::{MAX_BODY_BYTES, MAX_LIST_BYTES, MulticaOrchestrator};

type Result<T> = std::result::Result<T, OrchestratorError>;

const ISSUE: &str = "/api/issues/{id}";
const TIMELINE: &str = "/api/issues/{id}/timeline";
/// Response header of the timeline: which kinds of entry the server cut.
const TRUNCATED_HEADER: &str = "x-timeline-truncated";

#[derive(Deserialize)]
struct IssueRow {
    id: String,
    identifier: String,
    #[serde(default)]
    status: String,
    project_id: Option<String>,
    creator_type: String,
    creator_id: String,
    created_at: String,
    parent_issue_id: Option<String>,
    assignee_type: Option<String>,
    assignee_id: Option<String>,
    metadata: Option<Value>,
}

#[derive(Deserialize)]
struct EntryRow {
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    action: Option<String>,
    created_at: Option<String>,
    actor_type: Option<String>,
    actor_id: Option<String>,
    details: Option<Details>,
}

#[derive(Deserialize)]
struct Details {
    from: Option<String>,
    to: Option<String>,
}

fn remote(text: &str) -> Result<RemoteId> {
    RemoteId::new(text).map_err(|_| unexpected("Multica returned an invalid ID"))
}

fn time(text: &str) -> Result<Timestamp> {
    parse_rfc3339(text)
        .map(Timestamp)
        .ok_or_else(|| unexpected("Multica returned a record without a valid time"))
}

/// A key or a UUID: the only words the guard sends, and the only characters a path may carry.
fn path_word(word: &str) -> Result<&str> {
    let safe = !word.is_empty()
        && word.len() <= 36
        && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    safe.then_some(word)
        .ok_or_else(|| unexpected("not an issue key or id"))
}

fn activity(entry: &EntryRow) -> Result<Activity> {
    let (
        Some(id),
        Some(at),
        Some(Details {
            from: Some(from),
            to: Some(to),
        }),
    ) = (
        entry.id.as_deref(),
        entry.created_at.as_deref(),
        &entry.details,
    )
    else {
        return Err(unexpected("the timeline has a malformed status change"));
    };
    let actor = match (entry.actor_type.as_deref(), entry.actor_id.as_deref()) {
        (Some(kind), Some(id)) if !id.is_empty() => Some(Author {
            kind: AuthorKind::from_name(kind),
            id: remote(id)?,
        }),
        // The server's own moves (the pull request merge) may carry no actor id: the type alone
        // is kept, for `system` only. An agent or a member without an id stays unattributed.
        (Some("system"), _) => Some(Author {
            kind: AuthorKind::from_name("system"),
            id: remote("system")?,
        }),
        _ => None,
    };
    Ok(Activity {
        id: id.to_owned(),
        from: from.clone(),
        to: to.clone(),
        at: time(at)?,
        actor,
    })
}

#[async_trait]
impl MoveSource for MulticaOrchestrator {
    async fn move_issue(&self, word: &str) -> Result<MoveIssue> {
        let path = ISSUE.replace("{id}", path_word(word)?);
        let sent = self.call(Method::GET, ISSUE, &path, None).await?;
        let row: IssueRow = self.read(sent, MAX_BODY_BYTES).await?;
        Ok(MoveIssue {
            id: remote(&row.id)?,
            key: row.identifier,
            status: row.status,
            project_id: row.project_id,
            creator: Author {
                kind: AuthorKind::from_name(&row.creator_type),
                id: remote(&row.creator_id)?,
            },
            created_at: time(&row.created_at)?,
            has_parent: row.parent_issue_id.is_some_and(|parent| !parent.is_empty()),
            assignee: match (row.assignee_type.as_deref(), row.assignee_id.as_deref()) {
                (Some(kind), Some(id)) if !id.is_empty() => Some(Author {
                    kind: AuthorKind::from_name(kind),
                    id: remote(id)?,
                }),
                _ => None,
            },
            kind: row
                .metadata
                .as_ref()
                .and_then(|m| m.get("fogon_kind"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            rejects: [
                "design_review",
                "integration",
                "security_review",
                "qa_review",
            ]
            .into_iter()
            .map(|gate| {
                (
                    gate.to_owned(),
                    rejects_of(row.metadata.as_ref(), &format!("fogon_rejects_{gate}")),
                )
            })
            .collect(),
        })
    }

    async fn move_thread(&self, id: &RemoteId) -> Result<IssueThread> {
        IssueThreads::thread(self, id).await
    }

    async fn move_history(&self, id: &RemoteId) -> Result<History> {
        let path = TIMELINE.replace("{id}", uuid_text(id.as_str())?);
        let sent = self.call(Method::GET, TIMELINE, &path, None).await?;
        let truncated = sent
            .header(TRUNCATED_HEADER)
            .is_some_and(|value| value.split(',').any(|kind| kind.trim() == "activity"));
        let rows: Vec<EntryRow> = self.read(sent, MAX_LIST_BYTES).await?;
        let changes: Vec<&EntryRow> = rows
            .iter()
            .filter(|row| {
                row.kind.as_deref() == Some("activity")
                    && row.action.as_deref() == Some("status_changed")
            })
            .collect();
        // N9: the design rests on knowing who moved the issue.
        if !changes.is_empty() && changes.iter().all(|row| row.actor_type.is_none()) {
            return Err(unexpected("the timeline has no actors"));
        }
        let mut activities = changes
            .into_iter()
            .map(activity)
            .collect::<Result<Vec<_>>>()?;
        activities.sort_by_key(|a| a.at);
        Ok(History {
            activities,
            truncated,
        })
    }
}
