//! [`MetricsStore`] on the state database: issues, runs and token usage (migration 3).

use std::collections::{BTreeMap, HashSet};

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{
    BoardIssue, BoardRun, IssueBatch, IssueCursor, IssueKey, IssueTimeline, IssueTitle, ModelId,
    ProviderName, RemoteRun, RunStatus, RunTokens, StatusChange, StatusKey, StoreOutcome,
    StoredRun, TokenCounts, UsageLine,
};
use sea_query::{Expr, ExprTrait, Func, Query};
use sqlx::Row;
use sqlx::SqliteConnection;

use crate::db::{exec, fetch, int, opt_int, opt_text, text};
use crate::schema::{MetricIssues, MetricRuns, MetricStatusChanges, MetricUsage};
use crate::store::{SqliteStateStore, corrupt, new_id, read_remote};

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

/// The token sums of every run of `scope`, by the run's row id, in one read. The sums are made
/// here, not by `SUM`, which raises on integer overflow: a negative stored value counts as 0 and
/// the additions saturate at `u64::MAX`.
async fn scope_tokens(
    conn: &mut SqliteConnection,
    scope: &StateScope,
) -> Result<BTreeMap<String, RunTokens>, StateError> {
    let mut runs = Query::select();
    runs.column(MetricRuns::Id)
        .from(MetricRuns::Table)
        .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()));
    let mut select = Query::select();
    select
        .columns([
            MetricUsage::RunId,
            MetricUsage::InputTokens,
            MetricUsage::OutputTokens,
            MetricUsage::CacheReadTokens,
            MetricUsage::CacheWriteTokens,
        ])
        .from(MetricUsage::Table)
        .and_where(ExprTrait::in_subquery(Expr::col(MetricUsage::RunId), runs));
    let mut sums: BTreeMap<String, [u64; 4]> = BTreeMap::new();
    for row in fetch(conn, &select).await? {
        let sum = sums.entry(text(&row, "run_id")?).or_default();
        for (slot, column) in sum.iter_mut().zip([
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_write_tokens",
        ]) {
            let value = u64::try_from(int(&row, column)?).unwrap_or(0);
            *slot = Ord::min(slot.saturating_add(value), RunTokens::MAX);
        }
    }
    Ok(sums
        .into_iter()
        .map(|(id, [input, output, read, write])| {
            (id, RunTokens::counted(input, output, read, write))
        })
        .collect())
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

fn flag(row: &sqlx::sqlite::SqliteRow, column: &str) -> Result<bool, StateError> {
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

#[async_trait]
impl MetricsStore for SqliteStateStore {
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
        let mut select = Query::select();
        select
            .columns([
                MetricIssues::RemoteId,
                MetricIssues::UpdatedAt,
                MetricIssues::LastActivityAt,
                MetricIssues::Title,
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
        for stored in &batch.runs {
            let (added, updated) = store_run(&mut tx, scope, stored).await?;
            outcome.runs_added += u64::from(added);
            outcome.runs_updated += u64::from(updated);
        }
        tx.commit().await.map_err(|e| crate::db::driver_error(&e))?;
        Ok(outcome)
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
        let mut found = Vec::new();
        let mut index = BTreeMap::new();
        for row in fetch(&mut conn, &issues).await? {
            let remote = text(&row, "remote_id")?;
            let key = text(&row, "issue_key")?;
            index.insert(remote.clone(), found.len());
            found.push(IssueTimeline {
                issue: read_remote(&remote)?,
                key: IssueKey::new(&key).map_err(|_| corrupt("issue key", &key, "not valid"))?,
                truncated: flag(&row, "timeline_truncated")?,
                changes: Vec::new(),
            });
        }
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
        for row in fetch(&mut conn, &changes).await? {
            let issue = text(&row, "remote_issue_id")?;
            let status = |column: &str| {
                let value = text(&row, column)?;
                StatusKey::new(&value).map_err(|_| corrupt("status", &value, "not valid"))
            };
            let change = StatusChange {
                id: read_remote(&text(&row, "remote_id")?)?,
                at: Timestamp(int(&row, "changed_at")?),
                from: status("from_status")?,
                to: status("to_status")?,
            };
            let at = index
                .get(&issue)
                .ok_or_else(|| corrupt("issue", &issue, "status change without an issue"))?;
            found[*at].changes.push(change);
        }
        Ok(found)
    }

    async fn board(&self, scope: &StateScope) -> Result<Vec<BoardIssue>, StateError> {
        let mut conn = self.read().await?;
        let mut runs = Query::select();
        runs.columns([
            MetricRuns::Id,
            MetricRuns::RemoteId,
            MetricRuns::Role,
            MetricRuns::RemoteIssueId,
            MetricRuns::RemoteAgentId,
            MetricRuns::Status,
            MetricRuns::CreatedAt,
            MetricRuns::StartedAt,
            MetricRuns::CompletedAt,
        ])
        .from(MetricRuns::Table)
        .and_where(Expr::col(MetricRuns::Scope).eq(scope.as_str()));
        let mut by_issue: BTreeMap<String, Vec<BoardRun>> = BTreeMap::new();
        let mut tokens = scope_tokens(&mut conn, scope).await?;
        for row in fetch(&mut conn, &runs).await? {
            let status = text(&row, "status")?;
            by_issue
                .entry(text(&row, "remote_issue_id")?)
                .or_default()
                .push(BoardRun {
                    id: read_remote(&text(&row, "remote_id")?)?,
                    role: opt_text(&row, "role")?
                        .map(|id| Role::parse(&id).ok_or_else(|| corrupt("role", &id, "unknown")))
                        .transpose()?,
                    tokens: tokens.remove(&text(&row, "id")?).unwrap_or_default(),
                    agent: opt_text(&row, "remote_agent_id")?
                        .map(|id| read_remote(&id))
                        .transpose()?,
                    status: RunStatus::new(&status)
                        .map_err(|_| corrupt("run status", &status, "not valid"))?,
                    created_at: Timestamp(int(&row, "created_at")?),
                    started_at: opt_int(&row, "started_at")?.map(Timestamp),
                    completed_at: opt_int(&row, "completed_at")?.map(Timestamp),
                });
        }
        let mut issues = Query::select();
        issues
            .columns([
                MetricIssues::RemoteId,
                MetricIssues::IssueKey,
                MetricIssues::RemoteProjectId,
                MetricIssues::Status,
                MetricIssues::Title,
                MetricIssues::CreatedAt,
            ])
            .from(MetricIssues::Table)
            .and_where(Expr::col(MetricIssues::Scope).eq(scope.as_str()))
            .order_by(MetricIssues::RemoteId, sea_query::Order::Asc);
        fetch(&mut conn, &issues)
            .await?
            .iter()
            .map(|row| {
                let remote = text(row, "remote_id")?;
                let key = text(row, "issue_key")?;
                let status = text(row, "status")?;
                Ok(BoardIssue {
                    runs: by_issue.remove(&remote).unwrap_or_default(),
                    id: read_remote(&remote)?,
                    key: IssueKey::new(&key)
                        .map_err(|_| corrupt("issue key", &key, "not valid"))?,
                    // Kept escaped, and escaped again on the way out: a row edited by hand is no
                    // way around the rule.
                    title: opt_text(row, "title")?.map(|t| IssueTitle::new(&t)),
                    created_at: opt_int(row, "created_at")?.map(Timestamp),
                    status: StatusKey::new(&status)
                        .map_err(|_| corrupt("status", &status, "not valid"))?,
                    project: read_remote(&text(row, "remote_project_id")?)?,
                })
            })
            .collect()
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
        tx.commit().await.map_err(|e| crate::db::driver_error(&e))?;
        Ok(changed)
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
