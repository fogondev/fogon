//! [`RoutingStore`] on the state database: the watermark, the queue of issues to read and one row
//! per checked status move (migration 8). Every value is a bound parameter.

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::{StateScope, Timestamp};
use fogon_core::workflow::application::{MoveRow, QueuedIssue, RoutingStart, RoutingStore};
use sea_query::{Expr, ExprTrait, OnConflict, Order, Query};
use sqlx::SqliteConnection;

use crate::db::{driver_error, exec, fetch, int, text};
use crate::schema::{RoutingMove, RoutingQueue, RoutingWatermark};
use crate::store::{SqliteStateStore, read_remote};

/// The watermark row of the scope, when there is one.
async fn start_of(
    conn: &mut SqliteConnection,
    scope: &StateScope,
) -> Result<Option<RoutingStart>, StateError> {
    let mut select = Query::select();
    select
        .columns([RoutingWatermark::At, RoutingWatermark::QueueCursor])
        .from(RoutingWatermark::Table)
        .and_where(Expr::col(RoutingWatermark::Scope).eq(scope.as_str()));
    fetch(conn, &select)
        .await?
        .first()
        .map(|row| {
            Ok(RoutingStart {
                watermark: Timestamp(int(row, "at")?),
                cursor: Timestamp(int(row, "queue_cursor")?),
            })
        })
        .transpose()
}

fn insert_queue(
    scope: &StateScope,
    issue: (&str, &str),
    queued_at: Timestamp,
    failures: i64,
    ignore: bool,
) -> sea_query::InsertStatement {
    let mut insert = Query::insert();
    insert
        .into_table(RoutingQueue::Table)
        .columns([
            RoutingQueue::Scope,
            RoutingQueue::IssueId,
            RoutingQueue::IssueKey,
            RoutingQueue::QueuedAt,
            RoutingQueue::Failures,
        ])
        .values_panic([
            scope.as_str().into(),
            issue.0.into(),
            issue.1.into(),
            queued_at.0.into(),
            failures.into(),
        ]);
    if ignore {
        insert.on_conflict(
            OnConflict::columns([RoutingQueue::Scope, RoutingQueue::IssueId])
                .do_nothing()
                .to_owned(),
        );
    }
    insert
}

fn queue_row(scope: &StateScope, issue: &str) -> sea_query::DeleteStatement {
    let mut delete = Query::delete();
    delete
        .from_table(RoutingQueue::Table)
        .and_where(Expr::col(RoutingQueue::Scope).eq(scope.as_str()))
        .and_where(Expr::col(RoutingQueue::IssueId).eq(issue));
    delete
}

#[async_trait]
impl RoutingStore for SqliteStateStore {
    async fn begin(&self, scope: &StateScope, now: Timestamp) -> Result<RoutingStart, StateError> {
        let mut tx = self.write().await?;
        let start = if let Some(start) = start_of(&mut tx, scope).await? {
            start
        } else {
            let mut insert = Query::insert();
            insert
                .into_table(RoutingWatermark::Table)
                .columns([
                    RoutingWatermark::Scope,
                    RoutingWatermark::At,
                    RoutingWatermark::QueueCursor,
                ])
                .values_panic([scope.as_str().into(), now.0.into(), now.0.into()]);
            exec(&mut tx, &insert).await?;
            RoutingStart {
                watermark: now,
                cursor: now,
            }
        };
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(start)
    }

    async fn enqueue(
        &self,
        scope: &StateScope,
        issues: &[(fogon_core::factory::domain::RemoteId, String)],
        cursor: Timestamp,
        now: Timestamp,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        for (issue, key) in issues {
            let insert = insert_queue(scope, (issue.as_str(), key), now, 0, true);
            exec(&mut tx, &insert).await?;
        }
        let mut update = Query::update();
        update
            .table(RoutingWatermark::Table)
            .value(RoutingWatermark::QueueCursor, cursor.0)
            .and_where(Expr::col(RoutingWatermark::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingWatermark::QueueCursor).lt(cursor.0));
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn queued(
        &self,
        scope: &StateScope,
        limit: usize,
    ) -> Result<Vec<QueuedIssue>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                RoutingQueue::IssueId,
                RoutingQueue::IssueKey,
                RoutingQueue::Failures,
            ])
            .from(RoutingQueue::Table)
            .and_where(Expr::col(RoutingQueue::Scope).eq(scope.as_str()))
            // The row id grows with every insert: a failed issue goes to the back.
            .order_by_expr(Expr::cust("rowid"), Order::Asc)
            .limit(u64::try_from(limit).unwrap_or(u64::MAX));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| {
                Ok(QueuedIssue {
                    id: read_remote(&text(row, "issue_id")?)?,
                    key: text(row, "issue_key")?,
                    failures: u32::try_from(int(row, "failures")?).unwrap_or(u32::MAX),
                })
            })
            .collect()
    }

    async fn finish(
        &self,
        scope: &StateScope,
        issue: &fogon_core::factory::domain::RemoteId,
        rows: &[MoveRow],
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        for row in rows {
            let mut insert = Query::insert();
            insert
                .into_table(RoutingMove::Table)
                .columns([
                    RoutingMove::Scope,
                    RoutingMove::ActivityId,
                    RoutingMove::IssueId,
                    RoutingMove::ActorId,
                    RoutingMove::At,
                    RoutingMove::Outcome,
                    RoutingMove::Rule,
                ])
                .values_panic([
                    scope.as_str().into(),
                    row.activity.as_str().into(),
                    row.issue.as_str().into(),
                    row.actor.clone().into(),
                    row.at.0.into(),
                    row.outcome.into(),
                    row.rule.clone().into(),
                ])
                .on_conflict(
                    OnConflict::columns([RoutingMove::Scope, RoutingMove::ActivityId])
                        .do_nothing()
                        .to_owned(),
                );
            exec(&mut tx, &insert).await?;
        }
        exec(&mut tx, &queue_row(scope, issue.as_str())).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn fail(
        &self,
        scope: &StateScope,
        issue: &fogon_core::factory::domain::RemoteId,
        now: Timestamp,
    ) -> Result<u32, StateError> {
        let mut tx = self.write().await?;
        let mut select = Query::select();
        select
            .columns([RoutingQueue::IssueKey, RoutingQueue::Failures])
            .from(RoutingQueue::Table)
            .and_where(Expr::col(RoutingQueue::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingQueue::IssueId).eq(issue.as_str()));
        let Some(row) = fetch(&mut tx, &select).await?.into_iter().next() else {
            return Ok(0);
        };
        let key = text(&row, "issue_key")?;
        let failures = int(&row, "failures")?.saturating_add(1);
        exec(&mut tx, &queue_row(scope, issue.as_str())).await?;
        let insert = insert_queue(scope, (issue.as_str(), &key), now, failures, false);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(u32::try_from(failures).unwrap_or(u32::MAX))
    }
}
