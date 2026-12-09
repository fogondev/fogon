//! [`RoutingStore`] on the state database: the watermark, the queue of issues to read and one row
//! per checked status move (migration 8). Every value is a bound parameter.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::factory::domain::{StateScope, Timestamp};
use fogon_core::workflow::application::{
    MoveRow, QueuedIssue, RoutingStart, RoutingStore, RunStore,
};
use sea_query::{Expr, ExprTrait, OnConflict, Order, Query};
use sqlx::SqliteConnection;

use crate::db::{driver_error, exec, fetch, int, opt_text, text};
use crate::schema::{Routing, RoutingEscalation, RoutingMove, RoutingQueue, RoutingWatermark};
use crate::store::{SqliteStateStore, read_remote};

/// The escalation row of a subject with `failures` failed attempts and `done` (1 once handed
/// over); a subject that has a row is set to `done` when it is inserted done.
fn escalation_row(
    scope: &StateScope,
    subject: &str,
    now: Timestamp,
    (failures, done): (i64, i64),
) -> sea_query::InsertStatement {
    let mut insert = Query::insert();
    insert
        .into_table(RoutingEscalation::Table)
        .columns([
            RoutingEscalation::Scope,
            RoutingEscalation::Subject,
            RoutingEscalation::At,
            RoutingEscalation::Failures,
            RoutingEscalation::Done,
        ])
        .values_panic([
            scope.as_str().into(),
            subject.into(),
            now.0.into(),
            failures.into(),
            done.into(),
        ]);
    if done == 1 {
        insert.on_conflict(
            OnConflict::columns([RoutingEscalation::Scope, RoutingEscalation::Subject])
                .value(RoutingEscalation::Done, 1)
                .to_owned(),
        );
    }
    insert
}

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

    async fn escalated(
        &self,
        scope: &StateScope,
        subjects: &[String],
    ) -> Result<HashSet<String>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .column(RoutingEscalation::Subject)
            .from(RoutingEscalation::Table)
            .and_where(Expr::col(RoutingEscalation::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingEscalation::Done).eq(1))
            .and_where(
                Expr::col(RoutingEscalation::Subject).is_in(subjects.iter().map(String::as_str)),
            );
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| text(row, "subject"))
            .collect()
    }

    async fn escalate(
        &self,
        scope: &StateScope,
        subject: &str,
        now: Timestamp,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let insert = escalation_row(scope, subject, now, (0, 1));
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn reclassify(
        &self,
        scope: &StateScope,
        activity: &str,
        outcome: &str,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut update = Query::update();
        update
            .table(RoutingMove::Table)
            .value(RoutingMove::Outcome, outcome)
            .value(RoutingMove::Rule, Option::<String>::None)
            .and_where(Expr::col(RoutingMove::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingMove::ActivityId).eq(activity));
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn fail_subject(
        &self,
        scope: &StateScope,
        subject: &str,
        now: Timestamp,
    ) -> Result<u32, StateError> {
        let mut tx = self.write().await?;
        let mut insert = escalation_row(scope, subject, now, (1, 0));
        insert.on_conflict(
            OnConflict::columns([RoutingEscalation::Scope, RoutingEscalation::Subject])
                .value(
                    RoutingEscalation::Failures,
                    Expr::col(RoutingEscalation::Failures).add(1),
                )
                .to_owned(),
        );
        exec(&mut tx, &insert).await?;
        let mut select = Query::select();
        select
            .column(RoutingEscalation::Failures)
            .from(RoutingEscalation::Table)
            .and_where(Expr::col(RoutingEscalation::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingEscalation::Subject).eq(subject));
        let failures = fetch(&mut tx, &select)
            .await?
            .first()
            .map(|row| int(row, "failures"))
            .transpose()?
            .unwrap_or(1);
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(u32::try_from(failures).unwrap_or(u32::MAX))
    }

    async fn unescalated_moves(
        &self,
        scope: &StateScope,
        limit: usize,
    ) -> Result<Vec<MoveRow>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                RoutingMove::ActivityId,
                RoutingMove::IssueId,
                RoutingMove::ActorId,
                RoutingMove::At,
                RoutingMove::Rule,
            ])
            .from(RoutingMove::Table)
            .and_where(Expr::col(RoutingMove::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingMove::Outcome).eq("illegal_move"))
            .and_where(Expr::cust(
                "NOT EXISTS (SELECT 1 FROM routing_escalation e \
                 WHERE e.scope = routing_move.scope AND e.done = 1 \
                 AND e.subject = 'move:' || routing_move.activity_id)",
            ))
            // The rows that failed before go behind the others.
            .order_by_expr(
                Expr::cust(
                    "COALESCE((SELECT e.failures FROM routing_escalation e \
                     WHERE e.scope = routing_move.scope \
                     AND e.subject = 'move:' || routing_move.activity_id), 0)",
                ),
                Order::Asc,
            )
            .order_by(RoutingMove::At, Order::Asc)
            .limit(u64::try_from(limit).unwrap_or(u64::MAX));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| {
                Ok(MoveRow {
                    activity: text(row, "activity_id")?,
                    issue: read_remote(&text(row, "issue_id")?)?,
                    actor: opt_text(row, "actor_id")?,
                    at: Timestamp(int(row, "at")?),
                    outcome: "illegal_move",
                    rule: opt_text(row, "rule")?,
                })
            })
            .collect()
    }
}

#[async_trait]
impl RunStore for SqliteStateStore {
    async fn routed(
        &self,
        scope: &StateScope,
        runs: &[String],
    ) -> Result<HashMap<String, String>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([Routing::RunId, Routing::Outcome])
            .from(Routing::Table)
            .and_where(Expr::col(Routing::Scope).eq(scope.as_str()))
            .and_where(Expr::col(Routing::RunId).is_in(runs.iter().map(String::as_str)));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| Ok((text(row, "run_id")?, text(row, "outcome")?)))
            .collect()
    }

    async fn rewrite(
        &self,
        scope: &StateScope,
        (run, _): (&RemoteId, &RemoteId),
        outcome: &str,
        now: Timestamp,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut update = Query::update();
        update
            .table(Routing::Table)
            .value(Routing::Outcome, outcome)
            .value(Routing::DecidedAt, now.0)
            .and_where(Expr::col(Routing::Scope).eq(scope.as_str()))
            .and_where(Expr::col(Routing::RunId).eq(run.as_str()));
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn moves_between(
        &self,
        scope: &StateScope,
        issue: &RemoteId,
        actor: &str,
        window: (Timestamp, Timestamp),
    ) -> Result<Vec<MoveRow>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                RoutingMove::ActivityId,
                RoutingMove::At,
                RoutingMove::Outcome,
                RoutingMove::Rule,
            ])
            .from(RoutingMove::Table)
            .and_where(Expr::col(RoutingMove::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RoutingMove::IssueId).eq(issue.as_str()))
            .and_where(Expr::col(RoutingMove::ActorId).eq(actor))
            .and_where(Expr::col(RoutingMove::At).between(window.0.0, window.1.0))
            .order_by(RoutingMove::At, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| {
                Ok(MoveRow {
                    activity: text(row, "activity_id")?,
                    issue: issue.clone(),
                    actor: Some(actor.to_owned()),
                    at: Timestamp(int(row, "at")?),
                    outcome: match text(row, "outcome")?.as_str() {
                        "allowed" => "allowed",
                        "member" => "member",
                        "system" => "system",
                        _ => "illegal_move",
                    },
                    rule: opt_text(row, "rule")?,
                })
            })
            .collect()
    }

    async fn record(
        &self,
        scope: &StateScope,
        (run, issue): (&RemoteId, &RemoteId),
        outcome: &str,
        now: Timestamp,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut insert = Query::insert();
        insert
            .into_table(Routing::Table)
            .columns([
                Routing::Scope,
                Routing::RunId,
                Routing::IssueId,
                Routing::Outcome,
                Routing::DecidedAt,
            ])
            .values_panic([
                scope.as_str().into(),
                run.as_str().into(),
                issue.as_str().into(),
                outcome.into(),
                now.0.into(),
            ])
            .on_conflict(
                OnConflict::columns([Routing::Scope, Routing::RunId])
                    .do_nothing()
                    .to_owned(),
            );
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }
}
