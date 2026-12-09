//! [`UsageSource`] over the Multica REST API, coded against contract 1.2.x (`listIssues`,
//! `listIssueRuns`, `getIssueTimeline`, `listIssueComments`).
//!
//! Only the fields the contract lists are deserialized, one record at a time: a record that is
//! invalid is skipped with a warning naming its ID, and nothing else of it (descriptions,
//! run results, attributions) is read, kept or printed. A comment's text is read only to see what its
//! header says (the shape, never the words) and is dropped at once; its author and time are kept. An issue's title is untrusted:
//! it is escaped and cut to 200 characters as it is read, and never put in a warning. The messages of a
//! run (`listTaskMessages`, contract 1.12.0) give only counts and the guard's refusal lines: the
//! `output` of a tool is read to find that line and is never kept in any other case.

use std::collections::BTreeMap;
use std::sync::PoisonError;

use async_trait::async_trait;
use fogon_core::factory::application::{LiveProject, OrchestratorError, RETIRED_STATUSES};
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::metrics::application::{Collected, UsageSource};
use fogon_core::metrics::domain::{
    Actor, ActorKind, ChangeActor, IssueKey, IssueTitle, MessageEntry, ModelId, ProviderName,
    RemoteComment, RemoteIssue, RemoteRun, RunMessages, RunStatus, StatusChange, StatusKey,
    Timeline, TokenCounts, UsageLine, read_comment_shape,
};
use fogon_core::shared::domain::{parse_rfc3339, quote};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Number;
use serde_json::value::RawValue;

use crate::MulticaOrchestrator;
use crate::line::{MAX_MESSAGES_BYTES, TASK_MESSAGES};
use crate::sync::{unexpected, uuid_text};

type Result<T> = std::result::Result<T, OrchestratorError>;

const ISSUES: &str = "/api/issues";
const RUNS: &str = "/api/issues/{id}/task-runs";
const TIMELINE: &str = "/api/issues/{id}/timeline";
const COMMENTS: &str = "/api/issues/{id}/comments";
/// Response header of the comment list when the server left comments out.
const COMMENTS_TRUNCATED_HEADER: &str = "x-comments-truncated";
/// Response header of a page cursor: more comments exist than were returned.
const COMMENTS_NEXT_PAGE_HEADER: &str = "x-multica-next-before";
/// Response header of the timeline: which kinds of entry the server cut (`activity`, `comment`).
const TRUNCATED_HEADER: &str = "x-timeline-truncated";
const PAGE_SIZE: usize = 100;
/// 1 000 pages of 100 issues: a project with more is an error, not a silent cut.
const MAX_PAGES: usize = 1_000;
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct IssuePage {
    issues: Vec<Box<RawValue>>,
    /// The server sends no `has_more` (only Multica's CLI adds it), and `total` is the row count
    /// of this page when its count query fails, so it may be missing or too small.
    #[serde(default)]
    total: Option<u64>,
}

impl IssuePage {
    /// Whether another page may follow, as Multica's CLI decides it: an empty page ends the walk;
    /// a total larger than this page is trusted; otherwise only a full page asks for the next one.
    fn has_more(&self, offset: usize) -> bool {
        let returned = self.issues.len();
        match self.total.and_then(|total| usize::try_from(total).ok()) {
            _ if returned == 0 => false,
            Some(total) if total > returned => offset + returned < total,
            _ => returned == PAGE_SIZE,
        }
    }
}

#[derive(Deserialize)]
struct IssueRow {
    id: String,
    identifier: String,
    project_id: Option<String>,
    status: String,
    updated_at: String,
    last_activity_at: Option<String>,
    title: Option<String>,
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct RunRow {
    id: String,
    issue_id: String,
    agent_id: Option<String>,
    status: String,
    created_at: String,
    started_at: Option<String>,
    completed_at: Option<String>,
    usage: Option<Vec<UsageRow>>,
}

#[derive(Deserialize)]
struct UsageRow {
    provider: String,
    model: String,
    input_tokens: Number,
    output_tokens: Number,
    cache_read_tokens: Number,
    cache_write_tokens: Number,
}

/// An activity of the timeline. `details` is read only for `from` and `to`; comments and every
/// other kind of entry are ignored by their `type` and `action`.
#[derive(Deserialize)]
struct EntryRow {
    id: String,
    created_at: String,
    details: Option<Details>,
    actor_type: Option<String>,
    actor_id: Option<String>,
}

/// A comment of the list. `content` is read only for the shape of its header.
#[derive(Deserialize)]
struct CommentRow {
    id: Option<String>,
    author_type: String,
    author_id: Option<String>,
    content: String,
    created_at: String,
}

#[derive(Deserialize)]
struct Details {
    from: Option<String>,
    to: Option<String>,
}

#[derive(Deserialize)]
struct KindOnly {
    #[serde(rename = "type")]
    kind: Option<String>,
    action: Option<String>,
}

#[derive(Deserialize)]
struct IdOnly {
    id: String,
}

/// The start of a message: all the counts need, and what tells a `tool_result` apart.
#[derive(Deserialize)]
struct MessageHead {
    seq: u64,
    #[serde(rename = "type")]
    kind: String,
    tool: Option<String>,
}

/// The `output` of a `tool_result`, read only to look for the guard's refusal line and then
/// dropped. A value that is not text has no refusal.
#[derive(Deserialize)]
struct MessageOutput {
    output: Option<serde_json::Value>,
}

/// The counts and the guard's refusals of a run's messages. A message that does not parse is
/// skipped; no other text of any message is kept.
fn summarize_rows(run: &RemoteId, rows: &[Box<RawValue>]) -> RunMessages {
    let heads: Vec<(MessageHead, Option<String>)> = rows
        .iter()
        .filter_map(|raw| {
            let head = serde_json::from_str::<MessageHead>(raw.get()).ok()?;
            let output = (head.kind == "tool_result")
                .then(|| serde_json::from_str::<MessageOutput>(raw.get()).ok())
                .flatten()
                .and_then(|row| match row.output {
                    Some(serde_json::Value::String(text)) => Some(text),
                    _ => None,
                });
            Some((head, output))
        })
        .collect();
    RunMessages::summarize(
        run.clone(),
        heads.iter().map(|(head, output)| MessageEntry {
            seq: head.seq,
            kind: &head.kind,
            tool: head.tool.as_deref(),
            output: output.as_deref(),
        }),
    )
}

/// The name of a record in a warning: its ID (escaped and shortened), else its position.
fn label(kind: &str, raw: &RawValue, position: usize) -> String {
    match serde_json::from_str::<IdOnly>(raw.get()) {
        Ok(IdOnly { id }) => format!("{kind} {}", quote(&id)),
        Err(_) => format!("{kind} #{position}"),
    }
}

fn skipped(what: &str, why: &str) -> String {
    format!("{what} skipped: {why}")
}

fn time(text: &str) -> std::result::Result<Timestamp, &'static str> {
    parse_rfc3339(text).map(Timestamp).ok_or("bad timestamp")
}

fn tokens(value: &Number) -> std::result::Result<u64, &'static str> {
    value
        .as_u64()
        .filter(|n| i64::try_from(*n).is_ok())
        .ok_or("bad token count")
}

fn issue_from(row: IssueRow) -> std::result::Result<RemoteIssue, &'static str> {
    let updated_at = time(&row.updated_at)?;
    Ok(RemoteIssue {
        id: RemoteId::new(row.id).map_err(|_| "bad ID")?,
        key: IssueKey::new(row.identifier).map_err(|_| "bad issue key")?,
        status: StatusKey::new(row.status).map_err(|_| "bad status")?,
        updated_at,
        last_activity_at: row
            .last_activity_at
            .as_deref()
            .map_or(Ok(updated_at), time)?,
        // Untrusted text: escaped and cut here, before it goes anywhere (contract 1.3.0).
        title: row.title.as_deref().map(IssueTitle::new),
        created_at: row.created_at.as_deref().map(time).transpose()?,
    })
}

fn run_from(row: RunRow) -> std::result::Result<RemoteRun, &'static str> {
    let optional = |value: Option<&str>| value.map(time).transpose();
    // The sum of repeated (provider, model) lines must fit too.
    let mut lines: BTreeMap<(String, String), TokenCounts> = BTreeMap::new();
    for line in row.usage.unwrap_or_default() {
        let counts = TokenCounts {
            input: tokens(&line.input_tokens)?,
            output: tokens(&line.output_tokens)?,
            cache_read: tokens(&line.cache_read_tokens)?,
            cache_write: tokens(&line.cache_write_tokens)?,
        };
        let total = lines.entry((line.provider, line.model)).or_default();
        *total = total
            .checked_add(counts)
            .filter(|sum| sum.total().is_some_and(|n| i64::try_from(n).is_ok()))
            .ok_or("bad token count")?;
    }
    let usage = lines
        .into_iter()
        .map(|((provider, model), tokens)| {
            Ok(UsageLine {
                provider: ProviderName::new(provider).map_err(|_| "bad provider")?,
                model: ModelId::new(model).map_err(|_| "bad model")?,
                tokens,
            })
        })
        .collect::<std::result::Result<_, &'static str>>()?;
    Ok(RemoteRun {
        id: RemoteId::new(row.id).map_err(|_| "bad ID")?,
        issue: RemoteId::new(row.issue_id).map_err(|_| "bad issue ID")?,
        agent: row
            .agent_id
            .map(RemoteId::new)
            .transpose()
            .map_err(|_| "bad agent ID")?,
        status: RunStatus::new(row.status).map_err(|_| "bad status")?,
        created_at: time(&row.created_at)?,
        started_at: optional(row.started_at.as_deref())?,
        completed_at: optional(row.completed_at.as_deref())?,
        usage,
    })
}

fn change_from(row: EntryRow) -> std::result::Result<StatusChange, &'static str> {
    let details = row.details.ok_or("no details")?;
    // Activity IDs are UUIDs; anything else must at least be short printable ASCII (a UUID is).
    if !(1..=128).contains(&row.id.len()) || !row.id.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("bad ID");
    }
    Ok(StatusChange {
        id: RemoteId::new(row.id).map_err(|_| "bad ID")?,
        at: time(&row.created_at)?,
        from: StatusKey::new(details.from.ok_or("no from status")?).map_err(|_| "bad status")?,
        to: StatusKey::new(details.to.ok_or("no to status")?).map_err(|_| "bad status")?,
    })
}

/// Who moved the issue, when the activity says: the kind alone for `system`, which may carry no
/// ID; an agent or a member needs an ID that is valid text, else only the kind is kept.
fn actor_from(kind: Option<&str>, id: Option<&str>) -> Option<Actor> {
    let kind = ActorKind::from_name(kind?);
    Some(Actor {
        kind,
        id: id
            .filter(|id| !id.is_empty())
            .and_then(|id| RemoteId::new(id).ok()),
    })
}

fn comment_from(
    row: CommentRow,
    issue: &RemoteId,
    position: usize,
) -> std::result::Result<RemoteComment, &'static str> {
    let at = time(&row.created_at)?;
    let author = actor_from(Some(&row.author_type), row.author_id.as_deref()).ok_or("no author")?;
    // The contract lists no `id` for a comment: a missing one is named by its place, which a
    // whole-list replacement keeps stable.
    let id = row
        .id
        .unwrap_or_else(|| format!("comment-{}-{position}", at.0));
    let shape = (author.kind == ActorKind::Agent).then(|| read_comment_shape(&row.content));
    Ok(RemoteComment {
        id: RemoteId::new(id).map_err(|_| "bad ID")?,
        issue: issue.clone(),
        at,
        author,
        shape,
    })
}

impl MulticaOrchestrator {
    /// The workspace `id`, read once from `GET /api/workspaces` and kept.
    async fn workspace_id(&self) -> Result<String> {
        if let Some(id) = self
            .workspace_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            return Ok(id);
        }
        let id =
            self.workspace_row().await?.id.ok_or_else(|| {
                unexpected("GET /api/workspaces returned a workspace without an ID")
            })?;
        uuid_text(&id)?;
        *self
            .workspace_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(id.clone());
        Ok(id)
    }
}

impl MulticaOrchestrator {
    /// The issues of `projects` that sit in a status of [`RETIRED_STATUSES`] the workspace still
    /// has, as `(issue key, status)`. Nothing is read when the catalog has no such status.
    pub(crate) async fn issues_in_retired(
        &self,
        catalog: &[String],
        projects: &[LiveProject],
    ) -> Result<Vec<(String, String)>> {
        if !RETIRED_STATUSES
            .iter()
            .any(|retired| catalog.iter().any(|key| key == retired))
        {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for project in projects {
            for issue in self.issues(&project.id).await?.items {
                let status = issue.status.as_str();
                if RETIRED_STATUSES.contains(&status) {
                    found.push((issue.key.as_str().to_owned(), status.to_owned()));
                }
            }
        }
        Ok(found)
    }
}

#[async_trait]
impl UsageSource for MulticaOrchestrator {
    async fn issues(&self, project: &RemoteId) -> Result<Collected<RemoteIssue>> {
        let workspace = self.workspace_id().await?;
        let project_id = uuid_text(project.as_str())?;
        let mut collected = Collected::default();
        let mut offset = 0;
        for _ in 0..MAX_PAGES {
            let path = format!(
                "{ISSUES}?workspace_id={workspace}&project_id={project_id}&limit={PAGE_SIZE}&offset={offset}"
            );
            let sent = self.call(Method::GET, ISSUES, &path, None).await?;
            let page: IssuePage = self.read(sent, MAX_PAGE_BYTES).await?;
            for (position, raw) in page.issues.iter().enumerate() {
                let name = label("issue", raw, offset + position);
                let Ok(row) = serde_json::from_str::<IssueRow>(raw.get()) else {
                    collected.skipped.push(skipped(&name, "malformed record"));
                    continue;
                };
                // Issues of other projects, if a server ever sends them, are not ours.
                if row.project_id.as_deref() != Some(project_id) {
                    continue;
                }
                match issue_from(row) {
                    Ok(issue) => collected.items.push(issue),
                    Err(why) => collected.skipped.push(skipped(&name, why)),
                }
            }
            let more = page.has_more(offset);
            offset += page.issues.len();
            if !more {
                return Ok(collected);
            }
        }
        Err(unexpected(format!(
            "GET {ISSUES} has more than {MAX_PAGES} pages for one project"
        )))
    }

    async fn runs(&self, issue: &RemoteId) -> Result<Collected<RemoteRun>> {
        let id = uuid_text(issue.as_str())?;
        let path = RUNS.replace("{id}", id);
        let sent = self.call(Method::GET, RUNS, &path, None).await?;
        let rows: Vec<Box<RawValue>> = self.read(sent, MAX_PAGE_BYTES).await?;
        let mut collected = Collected::default();
        for (position, raw) in rows.iter().enumerate() {
            let name = label("run", raw, position);
            let Ok(row) = serde_json::from_str::<RunRow>(raw.get()) else {
                collected.skipped.push(skipped(&name, "malformed record"));
                continue;
            };
            if !row.issue_id.eq_ignore_ascii_case(id) {
                collected
                    .skipped
                    .push(skipped(&name, "it belongs to another issue"));
                continue;
            }
            match run_from(row) {
                Ok(run) => collected.items.push(run),
                Err(why) => collected.skipped.push(skipped(&name, why)),
            }
        }
        Ok(collected)
    }

    async fn status_changes(&self, issue: &RemoteId) -> Result<Timeline> {
        let id = uuid_text(issue.as_str())?;
        let path = TIMELINE.replace("{id}", id);
        let sent = self.call(Method::GET, TIMELINE, &path, None).await?;
        // The server says it cut the log in a header: `activity`, `comment` or both. Only a cut
        // of the activities makes the stage figures partial.
        let truncated = sent
            .header(TRUNCATED_HEADER)
            .is_some_and(|value| value.split(',').any(|kind| kind.trim() == "activity"));
        // Comments are in the body and cannot be filtered out, so one busy issue can pass the cap.
        // That issue is skipped, and listed as incomplete; the others are still collected.
        let Some(rows) = self
            .read_unless_too_large::<Vec<Box<RawValue>>>(sent, MAX_PAGE_BYTES)
            .await?
        else {
            return Ok(Timeline {
                truncated: true,
                skipped: vec![format!(
                    "issue {id}: its timeline is over {} MiB, skipped",
                    MAX_PAGE_BYTES / (1024 * 1024)
                )],
                ..Timeline::default()
            });
        };
        let mut timeline = Timeline {
            truncated,
            ..Timeline::default()
        };
        for (position, raw) in rows.iter().enumerate() {
            let is_status_change = serde_json::from_str::<KindOnly>(raw.get()).is_ok_and(|k| {
                k.kind.as_deref() == Some("activity")
                    && k.action.as_deref() == Some("status_changed")
            });
            if !is_status_change {
                continue;
            }
            let name = label("activity", raw, position);
            let Ok(row) = serde_json::from_str::<EntryRow>(raw.get()) else {
                timeline.skipped.push(skipped(&name, "malformed record"));
                continue;
            };
            let actor = actor_from(row.actor_type.as_deref(), row.actor_id.as_deref());
            match change_from(row) {
                Ok(change) => {
                    if let Some(actor) = actor {
                        timeline.actors.push(ChangeActor {
                            change: change.id.clone(),
                            issue: issue.clone(),
                            actor,
                        });
                    }
                    timeline.changes.push(change);
                }
                Err(why) => timeline.skipped.push(skipped(&name, why)),
            }
        }
        Ok(timeline)
    }

    async fn comments(&self, issue: &RemoteId) -> Result<Collected<RemoteComment>> {
        let id = uuid_text(issue.as_str())?;
        let path = format!("{}?fold=false", COMMENTS.replace("{id}", id));
        let sent = match self.call(Method::GET, COMMENTS, &path, None).await {
            Ok(sent) => sent,
            // An issue that is listed has a comment list; a server that has none for it says so
            // with a 404, and that is an issue with no comments, not a gone issue.
            Err(OrchestratorError::NotFound) => return Ok(Collected::default()),
            Err(error) => return Err(error),
        };
        let cut = sent
            .header(COMMENTS_TRUNCATED_HEADER)
            .is_some_and(|value| !value.trim().is_empty() && value.trim() != "false")
            || sent.header(COMMENTS_NEXT_PAGE_HEADER).is_some();
        let rows: Vec<Box<RawValue>> = self.read(sent, MAX_PAGE_BYTES).await?;
        let mut collected = Collected::default();
        if cut {
            collected.skipped.push(format!(
                "issue {id}: the server cut its comments, the counts are partial"
            ));
        }
        for (position, raw) in rows.iter().enumerate() {
            let name = label("comment", raw, position);
            let Ok(row) = serde_json::from_str::<CommentRow>(raw.get()) else {
                collected.skipped.push(skipped(&name, "malformed record"));
                continue;
            };
            match comment_from(row, issue, position) {
                Ok(comment) => collected.items.push(comment),
                Err(why) => collected.skipped.push(skipped(&name, why)),
            }
        }
        Ok(collected)
    }

    async fn run_message_stats(&self, run: &RemoteId) -> Result<RunMessages> {
        // A run the server cannot give (an ID that is not a UUID, a 404) is unreadable: its
        // counts mean nothing, and it is not asked for again.
        let Ok(id) = uuid_text(run.as_str()) else {
            return Ok(RunMessages::unreadable(run.clone()));
        };
        let path = format!("{}?since=0", TASK_MESSAGES.replace("{id}", id));
        let sent = match self.call(Method::GET, TASK_MESSAGES, &path, None).await {
            Ok(sent) => sent,
            Err(OrchestratorError::NotFound) => return Ok(RunMessages::unreadable(run.clone())),
            Err(error) => return Err(error),
        };
        let rows: Vec<Box<RawValue>> = self.read(sent, MAX_MESSAGES_BYTES).await?;
        Ok(summarize_rows(run, &rows))
    }
}
