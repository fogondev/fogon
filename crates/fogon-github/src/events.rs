//! The events of a repository, read with the user's own `gh` for the poll of a local orchestrator
//! (S13, D159): `GET /repos/{owner}/{repo}/events` as a conditional request. The second adapter of
//! the `Trigger` port: it makes the same `TriggerEvent` as the signed webhook of a deployed one.
//! GitHub delays this feed (its `X-Poll-Interval` and a lag of up to minutes), which is the price
//! of needing no public URL.

use async_trait::async_trait;
use fogon_core::work::application::{RepoEventSource, RepoEvents, WorkError};
use fogon_core::work::domain::TriggerEvent;
use serde_json::Value;

use crate::run::{Call, Polled};
use crate::{GhForge, split_repo};

/// Most events of one page the poll reads; the API returns 30 by default and 100 at most.
const PER_PAGE: u32 = 100;

fn unavailable() -> WorkError {
    WorkError::Unavailable("github events could not be read".to_owned())
}

fn text(value: &Value, pointer: &str) -> String {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The event of one entry of the feed, with its numeric id; none for a kind that is not an event of
/// Fogón (a push, a star) or an entry that does not read.
fn event_of(entry: &Value, repo: &str) -> Option<(u64, TriggerEvent)> {
    let id: u64 = entry.get("id")?.as_str()?.parse().ok()?;
    let (kind, subject, comment) = match entry.get("type")?.as_str()? {
        "IssuesEvent" => ("issues", "/payload/issue", false),
        "PullRequestEvent" => ("pull_request", "/payload/pull_request", false),
        "IssueCommentEvent" => ("issue_comment", "/payload/issue", true),
        _ => return None,
    };
    let action = text(entry, "/payload/action");
    if action.is_empty() {
        return None;
    }
    let (url, body) = if comment {
        (
            text(entry, "/payload/comment/html_url"),
            text(entry, "/payload/comment/body"),
        )
    } else {
        (
            text(entry, &format!("{subject}/html_url")),
            text(entry, &format!("{subject}/body")),
        )
    };
    Some((
        id,
        TriggerEvent {
            delivery: format!("gh-event-{id}"),
            kind: kind.to_owned(),
            action: Some(action),
            repo: repo.to_lowercase(),
            title: text(entry, &format!("{subject}/title")),
            url,
            number: entry
                .pointer(&format!("{subject}/number"))
                .and_then(Value::as_u64),
            sender: text(entry, "/actor/login"),
            text: body,
        },
    ))
}

#[async_trait]
impl RepoEventSource for GhForge {
    async fn events(&self, repo: &str, etag: Option<&str>) -> Result<RepoEvents, WorkError> {
        let (owner, name) = split_repo(repo).map_err(|_| unavailable())?;
        let path = format!("repos/{owner}/{name}/events?per_page={PER_PAGE}");
        match self.gh.get_conditional(&path, etag) {
            Ok(Polled::NotModified) => Ok(RepoEvents::NotModified),
            Ok(Polled::Fresh { etag, body }) => {
                let entries: Vec<Value> =
                    serde_json::from_slice(&body).map_err(|_| unavailable())?;
                Ok(RepoEvents::Fresh {
                    etag,
                    events: entries
                        .iter()
                        .filter_map(|entry| event_of(entry, repo))
                        .collect(),
                })
            }
            Err(Call::NotFound | Call::Failed) => Err(unavailable()),
        }
    }
}
