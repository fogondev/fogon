//! [`IssueNotes`] over the Multica REST API (`multica.yaml` 1.13.0): the comments of an issue with
//! their ids and parents, and a reply under one of them (part CH4 of the chat).
//!
//! Sent with the human's token, like the chat. Only the fields in the rows below are read.

use async_trait::async_trait;
use fogon_core::chat::application::{IssueNotes, NoteComment};
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::shared::domain::parse_rfc3339;
use fogon_core::workflow::domain::{Author, AuthorKind};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use crate::gate::comment_text_ok;
use crate::sync::{encode, unexpected, uuid_text};
use crate::{MAX_BODY_BYTES, MAX_LIST_BYTES, MulticaOrchestrator};

type Result<T> = std::result::Result<T, OrchestratorError>;

const COMMENTS: &str = "/api/issues/{id}/comments";

#[derive(Deserialize)]
struct Row {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    parent_id: Option<String>,
    author_type: String,
    author_id: String,
    content: String,
    created_at: String,
}

impl Row {
    /// The comment, or `None` when it has no usable id, author or time: it cannot be a note.
    fn into_comment(self) -> Option<NoteComment> {
        Some(NoteComment {
            id: RemoteId::new(self.id?).ok()?,
            parent: self.parent_id.and_then(|id| RemoteId::new(id).ok()),
            author: Author {
                kind: AuthorKind::from_name(&self.author_type),
                id: RemoteId::new(self.author_id).ok()?,
            },
            content: self.content,
            at: parse_rfc3339(&self.created_at)?,
        })
    }
}

#[async_trait]
impl IssueNotes for MulticaOrchestrator {
    async fn thread_comments(&self, issue: &RemoteId) -> Result<Vec<NoteComment>> {
        let path = format!(
            "{}?fold=false",
            COMMENTS.replace("{id}", uuid_text(issue.as_str())?)
        );
        let sent = match self.call(Method::GET, COMMENTS, &path, None).await {
            Ok(sent) => sent,
            // An issue with no comment list has no notes.
            Err(OrchestratorError::NotFound) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let rows: Vec<Row> = self.read(sent, MAX_LIST_BYTES).await?;
        let mut comments: Vec<NoteComment> =
            rows.into_iter().filter_map(Row::into_comment).collect();
        comments.sort_by_key(|c| c.at);
        Ok(comments)
    }

    async fn reply(&self, issue: &RemoteId, parent: &RemoteId, text: &str) -> Result<NoteComment> {
        if !comment_text_ok(text) {
            return Err(unexpected(
                "a comment is empty or over 64 KiB; nothing was sent",
            ));
        }
        let path = COMMENTS.replace("{id}", uuid_text(issue.as_str())?);
        let body = encode(&json!({"content": text, "parent_id": uuid_text(parent.as_str())?}))?;
        let sent = self.call(Method::POST, COMMENTS, &path, Some(body)).await?;
        let row: Row = self.read(sent, MAX_BODY_BYTES).await?;
        row.into_comment()
            .ok_or_else(|| unexpected("the posted comment came back without an id or a time"))
    }
}
