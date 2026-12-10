//! [`IssueThreads`] over the Multica REST API, for memory: which issue a run works on, who
//! created it and wrote each comment, and the brigade role of an agent.
//!
//! Only the fields listed in the rows below are read. Meant for an adapter built with
//! [`MulticaOrchestrator::for_run`], so it reads with the run's own task token.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::shared::domain::parse_rfc3339;
use fogon_core::workflow::application::IssueThreads;
use fogon_core::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread, ThreadComment};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use crate::sync::{unexpected, uuid_text};
use crate::{MAX_BODY_BYTES, MAX_LIST_BYTES, MulticaOrchestrator};

type Result<T> = std::result::Result<T, OrchestratorError>;

const AGENT: &str = "/api/agents/{id}";
const AGENT_TASKS: &str = "/api/agents/{id}/tasks";
const ISSUE: &str = "/api/issues/{id}";
const COMMENTS: &str = "/api/issues/{id}/comments";
/// Response header of the comment list when the server left comments out.
const TRUNCATED_HEADER: &str = "x-comments-truncated";
/// Response header of a page cursor: more comments exist than were returned.
const NEXT_PAGE_HEADER: &str = "x-multica-next-before";
/// How many recent runs of the agent are searched for the current one.
const RECENT_RUNS: usize = 20;

#[derive(Deserialize)]
struct TaskRow {
    id: String,
    issue_id: Option<String>,
}

#[derive(Deserialize)]
struct IssueRow {
    id: String,
    identifier: String,
    #[serde(default)]
    status: String,
    creator_type: String,
    creator_id: String,
}

#[derive(Deserialize)]
struct CommentRow {
    author_type: String,
    author_id: String,
    content: String,
    created_at: String,
    #[serde(default)]
    attachments: Option<Vec<Value>>,
    /// Contract 1.10.0: the last edit; an unreadable value is no value.
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    revision: Option<u64>,
}

#[derive(Deserialize)]
struct AgentRow {
    #[serde(default)]
    instructions: Option<String>,
}

fn remote(text: &str, what: &str) -> Result<RemoteId> {
    RemoteId::new(text).map_err(|_| unexpected(format!("Multica returned an invalid {what} ID")))
}

fn author(kind: &str, id: &str) -> Result<Author> {
    Ok(Author {
        kind: AuthorKind::from_name(kind),
        id: remote(id, "author")?,
    })
}

/// The `id` of the role pack an agent's instructions start with: a front matter block
/// (`---` lines) holding a line `id: <role>`.
fn role_of(instructions: &str) -> Option<String> {
    let mut lines = instructions.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for line in lines {
        let line = line.trim();
        if line == "---" {
            return None;
        }
        if let Some(value) = line.strip_prefix("id:") {
            let role = value.trim().trim_matches(['"', '\'']);
            let valid = !role.is_empty()
                && role
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            return valid.then(|| role.to_owned());
        }
    }
    None
}

impl MulticaOrchestrator {
    async fn issue_row(&self, issue: &str) -> Result<IssueRow> {
        let id = uuid_text(issue)?;
        let path = ISSUE.replace("{id}", id);
        let sent = self.call(Method::GET, ISSUE, &path, None).await?;
        let row: IssueRow = self.read(sent, MAX_BODY_BYTES).await?;
        if !row.id.eq_ignore_ascii_case(id) {
            return Err(unexpected(format!("GET {ISSUE} returned another issue")));
        }
        Ok(row)
    }
}

#[async_trait]
impl IssueThreads for MulticaOrchestrator {
    async fn run_issue(&self, agent: &RemoteId, run: &RemoteId) -> Result<IssueRef> {
        let agent_id = uuid_text(agent.as_str())?;
        let run_id = uuid_text(run.as_str())?;
        let path = format!(
            "{}?limit={RECENT_RUNS}",
            AGENT_TASKS.replace("{id}", agent_id)
        );
        let sent = self.call(Method::GET, AGENT_TASKS, &path, None).await?;
        let rows: Vec<TaskRow> = self.read(sent, MAX_LIST_BYTES).await?;
        let Some(issue) = rows
            .into_iter()
            .find(|row| row.id.eq_ignore_ascii_case(run_id))
            .and_then(|row| row.issue_id)
            // A chat turn has no issue: Multica lists it with `issue_id: ""`.
            .filter(|issue| !issue.trim().is_empty())
        else {
            return Err(OrchestratorError::NotFound);
        };
        let row = self.issue_row(&issue).await?;
        Ok(IssueRef {
            id: remote(&row.id, "issue")?,
            key: row.identifier,
            status: row.status,
        })
    }

    async fn thread(&self, issue: &RemoteId) -> Result<IssueThread> {
        let row = self.issue_row(issue.as_str()).await?;
        // Every comment, unfolded: a folded resolved thread would hide who wrote its replies.
        let path = format!(
            "{}?fold=false",
            COMMENTS.replace("{id}", uuid_text(issue.as_str())?)
        );
        let sent = self.call(Method::GET, COMMENTS, &path, None).await?;
        let truncated = sent
            .header(TRUNCATED_HEADER)
            .is_some_and(|value| !value.trim().is_empty() && value.trim() != "false")
            || sent.header(NEXT_PAGE_HEADER).is_some();
        let rows: Vec<CommentRow> = self.read(sent, MAX_LIST_BYTES).await?;
        let mut comments = Vec::with_capacity(rows.len());
        for c in rows {
            let at = parse_rfc3339(&c.created_at).ok_or_else(|| {
                unexpected(format!(
                    "GET {COMMENTS} returned a comment without a valid time"
                ))
            })?;
            comments.push(ThreadComment {
                author: author(&c.author_type, &c.author_id)?,
                body: c.content,
                at: Timestamp(at),
                attachments: c.attachments.map_or(0, |a| a.len()),
                updated_at: c
                    .updated_at
                    .as_deref()
                    .and_then(parse_rfc3339)
                    .map(Timestamp),
                revision: c.revision,
            });
        }
        comments.sort_by_key(|c| c.at.0);
        Ok(IssueThread {
            issue: IssueRef {
                id: remote(&row.id, "issue")?,
                key: row.identifier,
                status: row.status,
            },
            creator: author(&row.creator_type, &row.creator_id)?,
            comments,
            truncated,
        })
    }

    async fn agent_role(&self, agent: &RemoteId) -> Result<Option<String>> {
        let id = uuid_text(agent.as_str())?;
        let path = AGENT.replace("{id}", id);
        let sent = self.call(Method::GET, AGENT, &path, None).await?;
        let row: AgentRow = self.read(sent, MAX_BODY_BYTES).await?;
        Ok(row.instructions.as_deref().and_then(role_of))
    }
}

#[cfg(test)]
mod tests {
    use super::role_of;

    #[test]
    fn the_role_is_the_front_matter_id() {
        assert_eq!(
            role_of("---\nid: ciso\nname: CISO\n---\n# CISO"),
            Some("ciso".to_owned())
        );
        assert_eq!(
            role_of("---\nname: x\nid: \"chief-of-staff\"\n---"),
            Some("chief-of-staff".to_owned())
        );
        assert_eq!(role_of("id: ciso"), None, "no front matter");
        assert_eq!(
            role_of("---\nname: x\n---\nid: ciso"),
            None,
            "after the block"
        );
        assert_eq!(role_of("---\nid: CISO!\n---"), None, "not a role id");
    }
}
