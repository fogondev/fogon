//! [`MetricsStore`] on the state database: issues, runs and token usage (migration 3).

use std::collections::{BTreeMap, HashSet};

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{
    ActivityQuery, ActivityRecord, Actor, ActorKind, BoardIssue, ChangeActor, GuardRefusal,
    HeaderState, IssueBatch, IssueCursor, IssueKey, IssueTimeline, MessageShape, ModelId,
    ProviderName, Recipe, RemoteComment, RemoteRun, RunMessages, RunStatus, StoreOutcome,
    StoredComment, StoredRecipe, StoredRun, StoredRunMessages, TokenCounts, UsageLine,
};
use fogon_core::workflow::domain::MessageKind;
use sea_query::{Expr, ExprTrait, Func, Query};
use sqlx::Row;
use sqlx::SqliteConnection;

use crate::db::{exec, fetch, int, opt_int, opt_text, text};
use crate::schema::{
    MetricComments, MetricGuardRefusals, MetricIssues, MetricRunMessages, MetricRuns,
    MetricStatusChanges, MetricUsage,
};
use crate::store::{SqliteStateStore, corrupt, new_id, read_remote};

/// The actor of a stored row: its kind, as `ActorKind::as_str` wrote it, and its ID.
fn read_actor(kind: Option<String>, id: Option<String>) -> Result<Actor, StateError> {
    let kind = kind.ok_or_else(|| corrupt("actor", "", "no kind"))?;
    let known = [
        ActorKind::Member,
        ActorKind::Agent,
        ActorKind::System,
        ActorKind::Other,
    ]
    .into_iter()
    .find(|candidate| candidate.as_str() == kind)
    .ok_or_else(|| corrupt("actor kind", &kind, "unknown"))?;
    Ok(Actor {
        kind: known,
        id: id.map(|id| read_remote(&id)).transpose()?,
    })
}

/// What a stored run looked like: the columns `store_issue` compares to decide whether to write.
#[derive(PartialEq)]
struct RunColumns {
    issue: String,
    agent: Option<String>,
    role: Option<String>,
    status: String,
    created_at: i64,
    started_at: Option<i64>,
    completed_at: Option<i64>,
}

fn columns_of(stored: &StoredRun, old_role: Option<&str>) -> RunColumns {
    let run = &stored.run;
    RunColumns {
        issue: run.issue.to_string(),
        agent: run.agent.as_ref().map(ToString::to_string),
        // A role is never lost: the agent may have left the state since it was resolved.
        role: stored
            .role
            .map(|role| role.id().to_owned())
            .or_else(|| old_role.map(ToOwned::to_owned)),
        status: run.status.to_string(),
        created_at: run.created_at.0,
        started_at: run.started_at.map(|t| t.0),
        completed_at: run.completed_at.map(|t| t.0),
    }
}

type UsageKey = (String, String);
type UsageRows = BTreeMap<UsageKey, [i64; 4]>;

fn token_columns(tokens: TokenCounts) -> Result<[i64; 4], StateError> {
    let fit = |value: u64| {
        i64::try_from(value).map_err(|_| StateError::Invalid("a token count above i64::MAX".into()))
    };
    Ok([
        fit(tokens.input)?,
        fit(tokens.output)?,
        fit(tokens.cache_read)?,
        fit(tokens.cache_write)?,
    ])
}

fn usage_rows(run: &RemoteRun) -> Result<UsageRows, StateError> {
    run.usage
        .iter()
        .map(|line| {
            Ok((
                (line.provider.to_string(), line.model.to_string()),
                token_columns(line.tokens)?,
            ))
        })
        .collect()
}

async fn stored_usage(conn: &mut SqliteConnection, run_id: &str) -> Result<UsageRows, StateError> {
    let mut select = Query::select();
    select
        .columns([
            MetricUsage::Provider,
            MetricUsage::Model,
            MetricUsage::InputTokens,
            MetricUsage::OutputTokens,
            MetricUsage::CacheReadTokens,
            MetricUsage::CacheWriteTokens,
        ])
        .from(MetricUsage::Table)
        .and_where(Expr::col(MetricUsage::RunId).eq(run_id));
    let mut rows = UsageRows::new();
    for row in fetch(conn, &select).await? {
        rows.insert(
            (text(&row, "provider")?, text(&row, "model")?),
            [
                int(&row, "input_tokens")?,
                int(&row, "output_tokens")?,
                int(&row, "cache_read_tokens")?,
                int(&row, "cache_write_tokens")?,
            ],
        );
    }
    Ok(rows)
}

async fn insert_usage(
    conn: &mut SqliteConnection,
    run_id: &str,
    rows: &UsageRows,
) -> Result<(), StateError> {
    for ((provider, model), [input, output, cache_read, cache_write]) in rows {
        let mut insert = Query::insert();
        insert
            .into_table(MetricUsage::Table)
            .columns([
                MetricUsage::Id,
                MetricUsage::RunId,
                MetricUsage::Provider,
                MetricUsage::Model,
                MetricUsage::InputTokens,
                MetricUsage::OutputTokens,
                MetricUsage::CacheReadTokens,
                MetricUsage::CacheWriteTokens,
            ])
            .values_panic([
                new_id()?.as_str().into(),
                run_id.into(),
                provider.as_str().into(),
                model.as_str().into(),
                (*input).into(),
                (*output).into(),
                (*cache_read).into(),
                (*cache_write).into(),
            ]);
        exec(conn, &insert).await?;
    }
    Ok(())
}

async fn insert_issue_row(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    batch: &IssueBatch,
) -> Result<(), StateError> {
    let issue = &batch.issue;
    let mut insert = Query::insert();
    insert
        .into_table(MetricIssues::Table)
        .columns([
            MetricIssues::Id,
            MetricIssues::Scope,
            MetricIssues::RemoteId,
            MetricIssues::IssueKey,
            MetricIssues::RemoteProjectId,
            MetricIssues::Status,
            MetricIssues::UpdatedAt,
            MetricIssues::LastActivityAt,
            MetricIssues::CollectedAt,
            MetricIssues::TimelineTruncated,
            MetricIssues::Title,
            MetricIssues::CreatedAt,
        ])
        .values_panic([
            new_id()?.as_str().into(),
            scope.as_str().into(),
            issue.id.as_str().into(),
            issue.key.as_str().into(),
            batch.project.as_str().into(),
            issue.status.as_str().into(),
            issue.updated_at.0.into(),
            issue.last_activity_at.0.into(),
            batch.collected_at.0.into(),
            batch.timeline_truncated.into(),
            issue.title.as_ref().map(ToString::to_string).into(),
            issue.created_at.map(|at| at.0).into(),
        ]);
    exec(conn, &insert).await?;
    Ok(())
}

async fn store_issue_row(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    batch: &IssueBatch,
) -> Result<(), StateError> {
    let issue = &batch.issue;
    let mut select = Query::select();
    select
        .columns([
            MetricIssues::Id,
            MetricIssues::IssueKey,
            MetricIssues::RemoteProjectId,
            MetricIssues::Status,
            MetricIssues::UpdatedAt,
            MetricIssues::LastActivityAt,
            MetricIssues::TimelineTruncated,
            MetricIssues::Title,
            MetricIssues::CreatedAt,
        ])
        .from(MetricIssues::Table)
        .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricIssues::RemoteId).eq(issue.id.as_str()));
    let existing = fetch(conn, &select).await?;
    let title = issue.title.as_ref().map(ToString::to_string);
    let created_at = issue.created_at.map(|at| at.0);
    let Some(row) = existing.first() else {
        return insert_issue_row(conn, scope, batch).await;
    };
    let same = text(row, "issue_key")? == issue.key.as_str()
        && text(row, "remote_project_id")? == batch.project.as_str()
        && text(row, "status")? == issue.status.as_str()
        && int(row, "updated_at")? == issue.updated_at.0
        && int(row, "last_activity_at")? == issue.last_activity_at.0
        && flag(row, "timeline_truncated")? == batch.timeline_truncated
        && opt_text(row, "title")? == title
        && opt_int(row, "created_at")? == created_at;
    if !same {
        let mut update = Query::update();
        update
            .table(MetricIssues::Table)
            .values([
                (MetricIssues::IssueKey, issue.key.as_str().into()),
                (MetricIssues::RemoteProjectId, batch.project.as_str().into()),
                (MetricIssues::Status, issue.status.as_str().into()),
                (MetricIssues::UpdatedAt, issue.updated_at.0.into()),
                (
                    MetricIssues::LastActivityAt,
                    issue.last_activity_at.0.into(),
                ),
                (MetricIssues::CollectedAt, batch.collected_at.0.into()),
                (
                    MetricIssues::TimelineTruncated,
                    batch.timeline_truncated.into(),
                ),
                (MetricIssues::Title, title.into()),
                (MetricIssues::CreatedAt, created_at.into()),
            ])
            .and_where(Expr::col(MetricIssues::Id).eq(text(row, "id")?));
        exec(conn, &update).await?;
    }
    Ok(())
}

pub(crate) fn flag(row: &sqlx::sqlite::SqliteRow, column: &str) -> Result<bool, StateError> {
    row.try_get::<bool, _>(column)
        .map_err(|e| StateError::Corrupt(fogon_core::shared::domain::quote(&e.to_string())))
}

/// Stores the status changes the issue does not have yet (an activity never changes once
/// written); returns how many were new.
async fn store_changes(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    batch: &IssueBatch,
) -> Result<u64, StateError> {
    let mut select = Query::select();
    select
        .column(MetricStatusChanges::RemoteId)
        .from(MetricStatusChanges::Table)
        .and_where(Expr::col(MetricStatusChanges::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricStatusChanges::RemoteIssueId).eq(batch.issue.id.as_str()));
    let known: HashSet<String> = fetch(conn, &select)
        .await?
        .iter()
        .map(|row| text(row, "remote_id"))
        .collect::<Result<_, _>>()?;
    let mut added = 0;
    for change in batch
        .changes
        .iter()
        .filter(|c| !known.contains(c.id.as_str()))
    {
        let mut insert = Query::insert();
        insert
            .into_table(MetricStatusChanges::Table)
            .columns([
                MetricStatusChanges::Id,
                MetricStatusChanges::Scope,
                MetricStatusChanges::RemoteId,
                MetricStatusChanges::RemoteIssueId,
                MetricStatusChanges::FromStatus,
                MetricStatusChanges::ToStatus,
                MetricStatusChanges::ChangedAt,
            ])
            .values_panic([
                new_id()?.as_str().into(),
                scope.as_str().into(),
                change.id.as_str().into(),
                batch.issue.id.as_str().into(),
                change.from.as_str().into(),
                change.to.as_str().into(),
                change.at.0.into(),
            ]);
        exec(conn, &insert).await?;
        added += 1;
    }
    Ok(added)
}

/// Gives each stored status change of the batch the actor the orchestrator reported for it, and
/// marks the issue as collected with its conversation.
async fn store_actors(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    batch: &IssueBatch,
) -> Result<(), StateError> {
    for found in &batch.conversation.actors {
        let mut update = Query::update();
        update
            .table(MetricStatusChanges::Table)
            .value(MetricStatusChanges::ActorType, found.actor.kind.as_str())
            .value(
                MetricStatusChanges::ActorId,
                found.actor.id.as_ref().map(ToString::to_string),
            )
            .and_where(Expr::col(MetricStatusChanges::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricStatusChanges::RemoteId).eq(found.change.as_str()))
            .and_where(Expr::col(MetricStatusChanges::RemoteIssueId).eq(batch.issue.id.as_str()));
        exec(conn, &update).await?;
    }
    let mut mark = Query::update();
    mark.table(MetricIssues::Table)
        .value(MetricIssues::ConversationCollectedAt, batch.collected_at.0)
        .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricIssues::RemoteId).eq(batch.issue.id.as_str()));
    exec(conn, &mark).await?;
    Ok(())
}

/// Replaces the issue's comments with the batch's (a comment list is read whole, and a comment may
/// change); returns how many were new. A role resolved before is never lost.
async fn store_comments(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    batch: &IssueBatch,
) -> Result<u64, StateError> {
    let mut select = Query::select();
    select
        .columns([MetricComments::RemoteId, MetricComments::Role])
        .from(MetricComments::Table)
        .and_where(Expr::col(MetricComments::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricComments::RemoteIssueId).eq(batch.issue.id.as_str()));
    let mut known: BTreeMap<String, Option<String>> = BTreeMap::new();
    for row in fetch(conn, &select).await? {
        known.insert(text(&row, "remote_id")?, opt_text(&row, "role")?);
    }
    let mut delete = Query::delete();
    delete
        .from_table(MetricComments::Table)
        .and_where(Expr::col(MetricComments::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricComments::RemoteIssueId).eq(batch.issue.id.as_str()));
    exec(conn, &delete).await?;
    let mut added = 0;
    for stored in &batch.conversation.comments {
        let comment = &stored.comment;
        let old = known.get(comment.id.as_str());
        added += u64::from(old.is_none());
        let role = stored
            .role
            .map(|role| role.id().to_owned())
            .or_else(|| old.cloned().flatten());
        let shape = comment.shape.as_ref();
        let mut insert = Query::insert();
        insert
            .into_table(MetricComments::Table)
            .columns([
                MetricComments::Id,
                MetricComments::Scope,
                MetricComments::RemoteId,
                MetricComments::RemoteIssueId,
                MetricComments::CreatedAt,
                MetricComments::AuthorType,
                MetricComments::AuthorId,
                MetricComments::Role,
                MetricComments::MessageKind,
                MetricComments::Gate,
                MetricComments::Result,
                MetricComments::Transition,
                MetricComments::HeaderState,
            ])
            .values_panic([
                new_id()?.as_str().into(),
                scope.as_str().into(),
                comment.id.as_str().into(),
                batch.issue.id.as_str().into(),
                comment.at.0.into(),
                comment.author.kind.as_str().into(),
                comment.author.id.as_ref().map(ToString::to_string).into(),
                role.into(),
                shape.and_then(|s| s.kind).map(MessageKind::as_str).into(),
                shape.and_then(|s| s.gate.clone()).into(),
                shape.and_then(|s| s.result.clone()).into(),
                shape.and_then(|s| s.transition.clone()).into(),
                shape.map(|s| s.state.as_str()).into(),
            ]);
        exec(conn, &insert).await?;
    }
    Ok(added)
}

/// Replaces what the store knows of the messages of each run of the batch: the counts, and the
/// guard's refusals one by one.
async fn store_run_messages(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    batch: &IssueBatch,
) -> Result<(), StateError> {
    let to_i64 = |value: u64| {
        i64::try_from(value).map_err(|_| StateError::Invalid("a count above i64::MAX".into()))
    };
    for messages in &batch.run_messages {
        let run = messages.run.as_str();
        let mut delete = Query::delete();
        delete
            .from_table(MetricRunMessages::Table)
            .and_where(Expr::col(MetricRunMessages::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRunMessages::RemoteRunId).eq(run));
        exec(conn, &delete).await?;
        let mut delete = Query::delete();
        delete
            .from_table(MetricGuardRefusals::Table)
            .and_where(Expr::col(MetricGuardRefusals::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricGuardRefusals::RemoteRunId).eq(run));
        exec(conn, &delete).await?;
        let mut insert = Query::insert();
        insert
            .into_table(MetricRunMessages::Table)
            .columns([
                MetricRunMessages::Id,
                MetricRunMessages::Scope,
                MetricRunMessages::RemoteRunId,
                MetricRunMessages::RemoteIssueId,
                MetricRunMessages::Readable,
                MetricRunMessages::ToolCalls,
                MetricRunMessages::TextMessages,
                MetricRunMessages::CollectedAt,
            ])
            .values_panic([
                new_id()?.as_str().into(),
                scope.as_str().into(),
                run.into(),
                batch.issue.id.as_str().into(),
                messages.readable.into(),
                to_i64(messages.tool_calls)?.into(),
                to_i64(messages.text_messages)?.into(),
                batch.collected_at.0.into(),
            ]);
        exec(conn, &insert).await?;
        for refusal in &messages.refusals {
            let mut insert = Query::insert();
            insert
                .into_table(MetricGuardRefusals::Table)
                .columns([
                    MetricGuardRefusals::Id,
                    MetricGuardRefusals::Scope,
                    MetricGuardRefusals::RemoteRunId,
                    MetricGuardRefusals::Seq,
                    MetricGuardRefusals::Tool,
                    MetricGuardRefusals::Role,
                    MetricGuardRefusals::Reason,
                    MetricGuardRefusals::Rule,
                ])
                .values_panic([
                    new_id()?.as_str().into(),
                    scope.as_str().into(),
                    run.into(),
                    to_i64(refusal.seq)?.into(),
                    refusal.tool.clone().into(),
                    refusal.role.as_str().into(),
                    refusal.reason.as_str().into(),
                    refusal.rule.as_str().into(),
                ]);
            exec(conn, &insert).await?;
        }
    }
    Ok(())
}

async fn insert_run(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    stored: &StoredRun,
    usage: &UsageRows,
) -> Result<(), StateError> {
    let id = new_id()?;
    let new = columns_of(stored, None);
    let mut insert = Query::insert();
    insert
        .into_table(MetricRuns::Table)
        .columns([
            MetricRuns::Id,
            MetricRuns::Scope,
            MetricRuns::RemoteId,
            MetricRuns::RemoteIssueId,
            MetricRuns::RemoteAgentId,
            MetricRuns::Role,
            MetricRuns::Status,
            MetricRuns::CreatedAt,
            MetricRuns::StartedAt,
            MetricRuns::CompletedAt,
        ])
        .values_panic([
            id.as_str().into(),
            scope.as_str().into(),
            stored.run.id.as_str().into(),
            new.issue.into(),
            new.agent.into(),
            new.role.into(),
            new.status.into(),
            new.created_at.into(),
            new.started_at.into(),
            new.completed_at.into(),
        ]);
    exec(conn, &insert).await?;
    insert_usage(conn, id.as_str(), usage).await
}

/// Stores one run and its usage; returns `(added, updated)`.
async fn store_run(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    stored: &StoredRun,
) -> Result<(bool, bool), StateError> {
    let run = &stored.run;
    let usage = usage_rows(run)?;
    let mut select = Query::select();
    select
        .columns([
            MetricRuns::Id,
            MetricRuns::RemoteIssueId,
            MetricRuns::RemoteAgentId,
            MetricRuns::Role,
            MetricRuns::Status,
            MetricRuns::CreatedAt,
            MetricRuns::StartedAt,
            MetricRuns::CompletedAt,
        ])
        .from(MetricRuns::Table)
        .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricRuns::RemoteId).eq(run.id.as_str()));
    let existing = fetch(conn, &select).await?;
    let Some(row) = existing.first() else {
        insert_run(conn, scope, stored, &usage).await?;
        return Ok((true, false));
    };
    let id = text(row, "id")?;
    let old_role = opt_text(row, "role")?;
    let old = RunColumns {
        issue: text(row, "remote_issue_id")?,
        agent: opt_text(row, "remote_agent_id")?,
        role: old_role.clone(),
        status: text(row, "status")?,
        created_at: int(row, "created_at")?,
        started_at: opt_int(row, "started_at")?,
        completed_at: opt_int(row, "completed_at")?,
    };
    let new = columns_of(stored, old_role.as_deref());
    let mut changed = old != new;
    if changed {
        let mut update = Query::update();
        update
            .table(MetricRuns::Table)
            .values([
                (MetricRuns::RemoteIssueId, new.issue.into()),
                (MetricRuns::RemoteAgentId, new.agent.into()),
                (MetricRuns::Role, new.role.into()),
                (MetricRuns::Status, new.status.into()),
                (MetricRuns::CreatedAt, new.created_at.into()),
                (MetricRuns::StartedAt, new.started_at.into()),
                (MetricRuns::CompletedAt, new.completed_at.into()),
            ])
            .and_where(Expr::col(MetricRuns::Id).eq(id.as_str()));
        exec(conn, &update).await?;
    }
    if stored_usage(conn, &id).await? != usage {
        let mut delete = Query::delete();
        delete
            .from_table(MetricUsage::Table)
            .and_where(Expr::col(MetricUsage::RunId).eq(id.as_str()));
        exec(conn, &delete).await?;
        insert_usage(conn, &id, &usage).await?;
        changed = true;
    }
    Ok((false, changed))
}

fn started_or_created() -> Expr {
    Expr::expr(Func::coalesce([
        Expr::col(MetricRuns::StartedAt),
        Expr::col(MetricRuns::CreatedAt),
    ]))
}

/// The counts of every readable run of the scope, by run ID: tool calls and text messages.
async fn read_counts(
    conn: &mut SqliteConnection,
    scope: &StateScope,
) -> Result<BTreeMap<String, (u64, u64)>, StateError> {
    let mut counts = Query::select();
    counts
        .columns([
            MetricRunMessages::RemoteRunId,
            MetricRunMessages::ToolCalls,
            MetricRunMessages::TextMessages,
        ])
        .from(MetricRunMessages::Table)
        .and_where(Expr::col(MetricRunMessages::Scope).eq(scope.as_str()))
        .and_where(Expr::col(MetricRunMessages::Readable).eq(true));
    let mut read = BTreeMap::new();
    for row in fetch(conn, &counts).await? {
        read.insert(
            text(&row, "remote_run_id")?,
            (
                count(int(&row, "tool_calls")?)?,
                count(int(&row, "text_messages")?)?,
            ),
        );
    }
    Ok(read)
}

fn count(value: i64) -> Result<u64, StateError> {
    u64::try_from(value).map_err(|e| corrupt("count", &value.to_string(), e))
}

/// The guard's refusals of the scope, by run ID, each run's in sequence order.
async fn read_refusals(
    conn: &mut SqliteConnection,
    scope: &StateScope,
) -> Result<BTreeMap<String, Vec<GuardRefusal>>, StateError> {
    let mut select = Query::select();
    select
        .columns([
            MetricGuardRefusals::RemoteRunId,
            MetricGuardRefusals::Seq,
            MetricGuardRefusals::Tool,
            MetricGuardRefusals::Role,
            MetricGuardRefusals::Reason,
            MetricGuardRefusals::Rule,
        ])
        .from(MetricGuardRefusals::Table)
        .and_where(Expr::col(MetricGuardRefusals::Scope).eq(scope.as_str()))
        .order_by(MetricGuardRefusals::RemoteRunId, sea_query::Order::Asc)
        .order_by(MetricGuardRefusals::Seq, sea_query::Order::Asc);
    let mut refusals: BTreeMap<String, Vec<GuardRefusal>> = BTreeMap::new();
    for row in fetch(conn, &select).await? {
        refusals
            .entry(text(&row, "remote_run_id")?)
            .or_default()
            .push(GuardRefusal {
                seq: count(int(&row, "seq")?)?,
                tool: opt_text(&row, "tool")?,
                role: text(&row, "role")?,
                reason: text(&row, "reason")?,
                rule: text(&row, "rule")?,
            });
    }
    Ok(refusals)
}

#[async_trait]
impl MetricsStore for SqliteStateStore {
    async fn runs_without_recipe(
        &self,
        scope: &StateScope,
        created_since: Timestamp,
    ) -> Result<Vec<RemoteId>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .column(MetricRuns::RemoteId)
            .from(MetricRuns::Table)
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRuns::BrigadeRecipe).is_null())
            .and_where(Expr::col(MetricRuns::CreatedAt).gte(created_since.0))
            .order_by(MetricRuns::RemoteId, sea_query::Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| read_remote(&text(row, "remote_id")?))
            .collect()
    }

    async fn store_recipes(
        &self,
        scope: &StateScope,
        recipes: &[(RemoteId, Recipe)],
    ) -> Result<u64, StateError> {
        let mut tx = self.write().await?;
        let mut filled = 0;
        for (run, recipe) in recipes {
            let mut update = Query::update();
            update
                .table(MetricRuns::Table)
                .values([
                    (MetricRuns::RecipeRole, recipe.role.as_str().into()),
                    (
                        MetricRuns::RecipeCommit,
                        recipe.fogon_commit.as_str().into(),
                    ),
                    (
                        MetricRuns::RecipeRoleMdSha256,
                        recipe.role_md_sha256.clone().into(),
                    ),
                    (
                        MetricRuns::RecipePolicySha256,
                        recipe.policy_sha256.clone().into(),
                    ),
                    (MetricRuns::RecipeModel, recipe.model.clone().into()),
                    (MetricRuns::RecipeToggles, recipe.toggles.as_str().into()),
                    (MetricRuns::RoleRecipe, recipe.role_recipe().into()),
                    (MetricRuns::BrigadeRecipe, recipe.brigade_recipe().into()),
                ])
                .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
                .and_where(Expr::col(MetricRuns::RemoteId).eq(run.as_str()))
                .and_where(Expr::col(MetricRuns::BrigadeRecipe).is_null());
            filled += exec(&mut tx, &update).await?;
        }
        tx.commit().await.map_err(|e| crate::db::driver_error(&e))?;
        Ok(filled)
    }

    async fn recipes_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRecipe>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                MetricRuns::RemoteId,
                MetricRuns::RecipeRole,
                MetricRuns::RecipeCommit,
                MetricRuns::RecipeRoleMdSha256,
                MetricRuns::RecipePolicySha256,
                MetricRuns::RecipeModel,
                MetricRuns::RecipeToggles,
                MetricRuns::RoleRecipe,
                MetricRuns::BrigadeRecipe,
            ])
            .from(MetricRuns::Table)
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRuns::BrigadeRecipe).is_not_null())
            .and_where(started_or_created().gte(since.0))
            .and_where(started_or_created().lt(until.0))
            .order_by(MetricRuns::RemoteId, sea_query::Order::Asc);
        let mut found = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            let run = text(&row, "remote_id")?;
            let field = |name: &str| {
                opt_text(&row, name)?.ok_or_else(|| corrupt("recipe", &run, "a field is missing"))
            };
            let recipe = Recipe::new(
                &field("recipe_role")?,
                &field("recipe_commit")?,
                (
                    opt_text(&row, "recipe_role_md_sha256")?.as_deref(),
                    opt_text(&row, "recipe_policy_sha256")?.as_deref(),
                ),
                opt_text(&row, "recipe_model")?.as_deref(),
                &field("recipe_toggles")?,
            )
            .map_err(|e| corrupt("recipe", &run, e))?;
            found.push(StoredRecipe {
                run: read_remote(&run)?,
                recipe,
                role_recipe: field("role_recipe")?,
                brigade_recipe: field("brigade_recipe")?,
            });
        }
        Ok(found)
    }

    async fn issue_cursors(&self, scope: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        let mut conn = self.read().await?;
        let mut in_flight = Query::select();
        in_flight
            .column(MetricRuns::RemoteIssueId)
            .distinct()
            .from(MetricRuns::Table)
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRuns::Status).is_not_in([
                "completed",
                "failed",
                "cancelled",
            ]));
        let open: HashSet<String> = fetch(&mut conn, &in_flight)
            .await?
            .iter()
            .map(|row| text(row, "remote_issue_id"))
            .collect::<Result<_, _>>()?;
        // Runs that are over and whose messages were never stored: their issue is read again.
        let mut over = Query::select();
        over.columns([MetricRuns::RemoteId, MetricRuns::RemoteIssueId])
            .from(MetricRuns::Table)
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRuns::Status).is_in(["completed", "failed", "cancelled"]));
        let mut kept = Query::select();
        kept.column(MetricRunMessages::RemoteRunId)
            .from(MetricRunMessages::Table)
            .and_where(Expr::col(MetricRunMessages::Scope).eq(scope.as_str()));
        let kept: HashSet<String> = fetch(&mut conn, &kept)
            .await?
            .iter()
            .map(|row| text(row, "remote_run_id"))
            .collect::<Result<_, _>>()?;
        let mut uncollected: HashSet<String> = HashSet::new();
        for row in fetch(&mut conn, &over).await? {
            if !kept.contains(&text(&row, "remote_id")?) {
                uncollected.insert(text(&row, "remote_issue_id")?);
            }
        }
        let mut select = Query::select();
        select
            .columns([
                MetricIssues::RemoteId,
                MetricIssues::UpdatedAt,
                MetricIssues::LastActivityAt,
                MetricIssues::Title,
                MetricIssues::ConversationCollectedAt,
            ])
            .from(MetricIssues::Table)
            .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| {
                let remote = text(row, "remote_id")?;
                Ok(IssueCursor {
                    updated_at: Timestamp(int(row, "updated_at")?),
                    last_activity_at: Timestamp(int(row, "last_activity_at")?),
                    has_in_flight_run: open.contains(&remote),
                    has_title: opt_text(row, "title")?.is_some(),
                    has_conversation: opt_int(row, "conversation_collected_at")?.is_some(),
                    has_uncollected_messages: uncollected.contains(&remote),
                    issue: read_remote(&remote)?,
                })
            })
            .collect()
    }

    async fn store_issue(
        &self,
        scope: &StateScope,
        batch: IssueBatch,
    ) -> Result<StoreOutcome, StateError> {
        let mut tx = self.write().await?;
        store_issue_row(&mut tx, scope, &batch).await?;
        let mut outcome = StoreOutcome {
            changes_added: store_changes(&mut tx, scope, &batch).await?,
            ..StoreOutcome::default()
        };
        store_actors(&mut tx, scope, &batch).await?;
        outcome.comments_added = store_comments(&mut tx, scope, &batch).await?;
        for stored in &batch.runs {
            let (added, updated) = store_run(&mut tx, scope, stored).await?;
            outcome.runs_added += u64::from(added);
            outcome.runs_updated += u64::from(updated);
        }
        store_run_messages(&mut tx, scope, &batch).await?;
        tx.commit().await.map_err(|e| crate::db::driver_error(&e))?;
        Ok(outcome)
    }

    async fn message_runs(
        &self,
        scope: &StateScope,
        issue: &RemoteId,
    ) -> Result<HashSet<RemoteId>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .column(MetricRunMessages::RemoteRunId)
            .from(MetricRunMessages::Table)
            .and_where(Expr::col(MetricRunMessages::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRunMessages::RemoteIssueId).eq(issue.as_str()));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| read_remote(&text(row, "remote_run_id")?))
            .collect()
    }

    async fn run_messages_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRunMessages>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                MetricRuns::RemoteId,
                MetricRuns::RemoteIssueId,
                MetricRuns::Role,
                MetricRuns::CreatedAt,
                MetricRuns::StartedAt,
            ])
            .from(MetricRuns::Table)
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(started_or_created().gte(since.0))
            .and_where(started_or_created().lt(until.0))
            .order_by(MetricRuns::RemoteId, sea_query::Order::Asc);
        let runs = fetch(&mut conn, &select).await?;

        let read = read_counts(&mut conn, scope).await?;
        let mut refusals = read_refusals(&mut conn, scope).await?;

        let mut keys_select = Query::select();
        keys_select
            .columns([MetricIssues::RemoteId, MetricIssues::IssueKey])
            .from(MetricIssues::Table)
            .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()));
        let mut keys = BTreeMap::new();
        for row in fetch(&mut conn, &keys_select).await? {
            keys.insert(text(&row, "remote_id")?, text(&row, "issue_key")?);
        }
        let mut found = Vec::new();
        for row in runs {
            let run_id = text(&row, "remote_id")?;
            let Some(&(tool_calls, text_messages)) = read.get(&run_id) else {
                continue;
            };
            let issue_id = text(&row, "remote_issue_id")?;
            let key = keys
                .get(&issue_id)
                .ok_or_else(|| corrupt("issue", &issue_id, "run without an issue"))?;
            let role = opt_text(&row, "role")?
                .map(|id| Role::parse(&id).ok_or_else(|| corrupt("role", &id, "unknown")))
                .transpose()?;
            found.push(StoredRunMessages {
                issue_key: IssueKey::new(key)
                    .map_err(|_| corrupt("issue key", key, "not valid"))?,
                role,
                at: Timestamp(opt_int(&row, "started_at")?.unwrap_or(int(&row, "created_at")?)),
                messages: RunMessages {
                    run: read_remote(&run_id)?,
                    readable: true,
                    tool_calls,
                    text_messages,
                    refusals: refusals.remove(&run_id).unwrap_or_default(),
                },
            });
        }
        Ok(found)
    }

    async fn timelines(&self, scope: &StateScope) -> Result<Vec<IssueTimeline>, StateError> {
        let mut conn = self.read().await?;
        let mut issues = Query::select();
        issues
            .columns([
                MetricIssues::RemoteId,
                MetricIssues::IssueKey,
                MetricIssues::TimelineTruncated,
            ])
            .from(MetricIssues::Table)
            .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()))
            .order_by(MetricIssues::RemoteId, sea_query::Order::Asc);
        let issue_rows = fetch(&mut conn, &issues).await?;
        let mut changes = Query::select();
        changes
            .columns([
                MetricStatusChanges::RemoteId,
                MetricStatusChanges::RemoteIssueId,
                MetricStatusChanges::FromStatus,
                MetricStatusChanges::ToStatus,
                MetricStatusChanges::ChangedAt,
            ])
            .from(MetricStatusChanges::Table)
            .and_where(Expr::col(MetricStatusChanges::Scope).eq(scope.as_str()))
            .order_by(MetricStatusChanges::ChangedAt, sea_query::Order::Asc)
            .order_by(MetricStatusChanges::RemoteId, sea_query::Order::Asc);
        let change_rows = fetch(&mut conn, &changes).await?;
        crate::activity::assemble_timelines(&issue_rows, &change_rows)
    }

    async fn board(
        &self,
        scope: &StateScope,
        window_start: Timestamp,
    ) -> Result<Vec<BoardIssue>, StateError> {
        let mut conn = self.read().await?;
        crate::activity::board(&mut conn, scope, window_start).await
    }

    async fn board_timelines(
        &self,
        scope: &StateScope,
        window_start: Timestamp,
    ) -> Result<Vec<IssueTimeline>, StateError> {
        let mut conn = self.read().await?;
        crate::activity::board_timelines(&mut conn, scope, window_start).await
    }

    async fn activity(
        &self,
        scope: &StateScope,
        query: &ActivityQuery,
    ) -> Result<Vec<ActivityRecord>, StateError> {
        let mut conn = self.read().await?;
        crate::activity::activity(&mut conn, scope, query).await
    }

    async fn assign_role(
        &self,
        scope: &StateScope,
        agent: &RemoteId,
        role: Role,
    ) -> Result<u64, StateError> {
        let mut tx = self.write().await?;
        let mut update = Query::update();
        update
            .table(MetricRuns::Table)
            .value(MetricRuns::Role, role.id())
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricRuns::RemoteAgentId).eq(agent.as_str()))
            .and_where(Expr::col(MetricRuns::Role).is_null());
        let changed = exec(&mut tx, &update).await?;
        let mut comments = Query::update();
        comments
            .table(MetricComments::Table)
            .value(MetricComments::Role, role.id())
            .and_where(Expr::col(MetricComments::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricComments::AuthorId).eq(agent.as_str()))
            .and_where(Expr::col(MetricComments::AuthorType).eq(ActorKind::Agent.as_str()))
            .and_where(Expr::col(MetricComments::Role).is_null());
        exec(&mut tx, &comments).await?;
        tx.commit().await.map_err(|e| crate::db::driver_error(&e))?;
        Ok(changed)
    }

    async fn change_actors(&self, scope: &StateScope) -> Result<Vec<ChangeActor>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                MetricStatusChanges::RemoteId,
                MetricStatusChanges::RemoteIssueId,
                MetricStatusChanges::ActorType,
                MetricStatusChanges::ActorId,
            ])
            .from(MetricStatusChanges::Table)
            .and_where(Expr::col(MetricStatusChanges::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricStatusChanges::ActorType).is_not_null())
            .order_by(MetricStatusChanges::RemoteId, sea_query::Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| {
                Ok(ChangeActor {
                    change: read_remote(&text(row, "remote_id")?)?,
                    issue: read_remote(&text(row, "remote_issue_id")?)?,
                    actor: read_actor(opt_text(row, "actor_type")?, opt_text(row, "actor_id")?)?,
                })
            })
            .collect()
    }

    async fn comments_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredComment>, StateError> {
        let mut conn = self.read().await?;
        let mut keys_select = Query::select();
        keys_select
            .columns([MetricIssues::RemoteId, MetricIssues::IssueKey])
            .from(MetricIssues::Table)
            .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()));
        let mut keys = BTreeMap::new();
        for row in fetch(&mut conn, &keys_select).await? {
            keys.insert(text(&row, "remote_id")?, text(&row, "issue_key")?);
        }
        let mut select = Query::select();
        select
            .columns([
                MetricComments::RemoteId,
                MetricComments::RemoteIssueId,
                MetricComments::CreatedAt,
                MetricComments::AuthorType,
                MetricComments::AuthorId,
                MetricComments::Role,
                MetricComments::MessageKind,
                MetricComments::Gate,
                MetricComments::Result,
                MetricComments::Transition,
                MetricComments::HeaderState,
            ])
            .from(MetricComments::Table)
            .and_where(Expr::col(MetricComments::Scope).eq(scope.as_str()))
            .and_where(Expr::col(MetricComments::CreatedAt).gte(since.0))
            .and_where(Expr::col(MetricComments::CreatedAt).lt(until.0))
            .order_by(MetricComments::CreatedAt, sea_query::Order::Asc)
            .order_by(MetricComments::RemoteId, sea_query::Order::Asc);
        let mut comments = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            let issue_id = text(&row, "remote_issue_id")?;
            let key = keys
                .get(&issue_id)
                .ok_or_else(|| corrupt("issue", &issue_id, "comment without an issue"))?;
            let role = opt_text(&row, "role")?
                .map(|id| Role::parse(&id).ok_or_else(|| corrupt("role", &id, "unknown")))
                .transpose()?;
            let state = opt_text(&row, "header_state")?
                .map(|name| {
                    HeaderState::parse(&name)
                        .ok_or_else(|| corrupt("header state", &name, "unknown"))
                })
                .transpose()?;
            let kind = opt_text(&row, "message_kind")?
                .map(|name| {
                    name.parse::<MessageKind>()
                        .map_err(|_| corrupt("message kind", &name, "unknown"))
                })
                .transpose()?;
            comments.push(StoredComment {
                issue_key: IssueKey::new(key)
                    .map_err(|_| corrupt("issue key", key, "not valid"))?,
                role,
                comment: RemoteComment {
                    id: read_remote(&text(&row, "remote_id")?)?,
                    issue: read_remote(&issue_id)?,
                    at: Timestamp(int(&row, "created_at")?),
                    author: read_actor(
                        opt_text(&row, "author_type")?,
                        opt_text(&row, "author_id")?,
                    )?,
                    shape: state.map(|state| MessageShape {
                        state,
                        kind,
                        gate: opt_text(&row, "gate").unwrap_or_default(),
                        result: opt_text(&row, "result").unwrap_or_default(),
                        transition: opt_text(&row, "transition").unwrap_or_default(),
                    }),
                },
            });
        }
        Ok(comments)
    }

    async fn runs_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                MetricRuns::Id,
                MetricRuns::RemoteId,
                MetricRuns::RemoteIssueId,
                MetricRuns::RemoteAgentId,
                MetricRuns::Role,
                MetricRuns::Status,
                MetricRuns::CreatedAt,
                MetricRuns::StartedAt,
                MetricRuns::CompletedAt,
            ])
            .from(MetricRuns::Table)
            .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()))
            .and_where(started_or_created().gte(since.0))
            .and_where(started_or_created().lt(until.0))
            .order_by(MetricRuns::RemoteId, sea_query::Order::Asc);
        let mut keys_select = Query::select();
        keys_select
            .columns([MetricIssues::RemoteId, MetricIssues::IssueKey])
            .from(MetricIssues::Table)
            .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()));
        let mut keys = BTreeMap::new();
        for row in fetch(&mut conn, &keys_select).await? {
            keys.insert(text(&row, "remote_id")?, text(&row, "issue_key")?);
        }
        let mut runs = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            let issue_id = text(&row, "remote_issue_id")?;
            let issue_key = keys
                .get(&issue_id)
                .ok_or_else(|| corrupt("issue", &issue_id, "run without an issue"))?;
            let issue_key = IssueKey::new(issue_key)
                .map_err(|_| corrupt("issue key", issue_key, "not valid"))?;
            let usage = stored_usage(&mut conn, &text(&row, "id")?).await?;
            let role = opt_text(&row, "role")?
                .map(|id| Role::parse(&id).ok_or_else(|| corrupt("role", &id, "unknown")))
                .transpose()?;
            let bad = |what: &str, value: &str| corrupt(what, value, "not valid");
            let status = text(&row, "status")?;
            let usage_lines = usage
                .into_iter()
                .map(|((provider, model), counts)| {
                    let to_u64 = |value: i64| {
                        u64::try_from(value)
                            .map_err(|e| corrupt("token count", &value.to_string(), e))
                    };
                    Ok(UsageLine {
                        provider: ProviderName::new(&provider)
                            .map_err(|_| bad("provider", &provider))?,
                        model: ModelId::new(&model).map_err(|_| bad("model", &model))?,
                        tokens: TokenCounts {
                            input: to_u64(counts[0])?,
                            output: to_u64(counts[1])?,
                            cache_read: to_u64(counts[2])?,
                            cache_write: to_u64(counts[3])?,
                        },
                    })
                })
                .collect::<Result<Vec<_>, StateError>>()?;
            runs.push(StoredRun {
                issue_key,
                role,
                run: RemoteRun {
                    id: read_remote(&text(&row, "remote_id")?)?,
                    issue: read_remote(&text(&row, "remote_issue_id")?)?,
                    agent: opt_text(&row, "remote_agent_id")?
                        .map(|id| read_remote(&id))
                        .transpose()?,
                    status: RunStatus::new(&status).map_err(|_| bad("run status", &status))?,
                    created_at: Timestamp(int(&row, "created_at")?),
                    started_at: opt_int(&row, "started_at")?.map(Timestamp),
                    completed_at: opt_int(&row, "completed_at")?.map(Timestamp),
                    usage: usage_lines,
                },
            });
        }
        Ok(runs)
    }
}
