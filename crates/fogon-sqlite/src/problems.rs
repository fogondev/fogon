//! [`ProblemStore`] on the state database: one row per open problem (migration 18). Every value
//! is a bound parameter.

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::problem::application::{ProblemStore, Recorded, StoredProblem};
use fogon_core::problem::domain::{Kind, NewProblem, Status};
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteRow;

use crate::db::{driver_error, exec, fetch, int, opt_int, opt_text, text};
use crate::schema::Problems;
use crate::store::{SqliteStateStore, corrupt};

const COLUMNS: [Problems; 11] = [
    Problems::Id,
    Problems::Project,
    Problems::Kind,
    Problems::Summary,
    Problems::Details,
    Problems::Run,
    Problems::Count,
    Problems::FirstSeenAt,
    Problems::LastSeenAt,
    Problems::Status,
    Problems::ResolvedAt,
];

fn problem_of(row: &SqliteRow) -> Result<StoredProblem, StateError> {
    let kind = text(row, "kind")?;
    let status = text(row, "status")?;
    Ok(StoredProblem {
        id: text(row, "id")?,
        project: text(row, "project")?,
        kind: Kind::parse(&kind).ok_or_else(|| corrupt("problem kind", &kind, "unknown"))?,
        summary: text(row, "summary")?,
        details: opt_text(row, "details")?,
        run: opt_text(row, "run")?,
        count: u32::try_from(int(row, "count")?).map_err(|e| corrupt("problem count", "", e))?,
        first_seen_at: int(row, "first_seen_at")?,
        last_seen_at: int(row, "last_seen_at")?,
        status: Status::parse(&status)
            .ok_or_else(|| corrupt("problem status", &status, "unknown"))?,
        resolved_at: opt_int(row, "resolved_at")?,
    })
}

async fn load(conn: &mut SqliteConnection, id: &str) -> Result<Option<StoredProblem>, StateError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(Problems::Table)
        .and_where(Expr::col(Problems::Id).eq(id));
    let rows = fetch(conn, &select).await?;
    rows.first().map(problem_of).transpose()
}

#[async_trait]
impl ProblemStore for SqliteStateStore {
    async fn record_problem(&self, report: &NewProblem) -> Result<Recorded, StateError> {
        // `BEGIN IMMEDIATE`: the MCP servers of two agents and the daemon share the file, and the
        // select-then-write below must not interleave with another process's.
        let mut tx = self.write().await?;
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(Problems::Table)
            .and_where(Expr::col(Problems::Project).eq(report.project.as_str()))
            .and_where(Expr::col(Problems::Kind).eq(report.kind.id()))
            .and_where(Expr::col(Problems::Key).eq(report.key.as_str()))
            .and_where(Expr::col(Problems::Status).eq(Status::Open.id()))
            .order_by(Problems::LastSeenAt, Order::Desc)
            .limit(1);
        let rows = fetch(&mut tx, &select).await?;
        if let Some(found) = rows.first() {
            let mut problem = problem_of(found)?;
            let last_seen = std::cmp::max(report.at, problem.last_seen_at);
            let details = report.details.clone().or_else(|| problem.details.clone());
            let run = report.run.clone().or_else(|| problem.run.clone());
            let mut update = Query::update();
            update
                .table(Problems::Table)
                .value(Problems::Count, i64::from(problem.count) + 1)
                .value(Problems::LastSeenAt, last_seen)
                .value(Problems::Details, details.clone())
                .value(Problems::Run, run.clone())
                .and_where(Expr::col(Problems::Id).eq(problem.id.as_str()));
            exec(&mut tx, &update).await?;
            tx.commit().await.map_err(|e| driver_error(&e))?;
            problem.count += 1;
            problem.last_seen_at = last_seen;
            problem.details = details;
            problem.run = run;
            return Ok(Recorded {
                problem,
                created: false,
            });
        }
        let id = crate::store::new_id()?.to_string();
        let mut insert = Query::insert();
        insert
            .into_table(Problems::Table)
            .columns(COLUMNS.iter().copied().chain([Problems::Key]))
            .values_panic([
                id.as_str().into(),
                report.project.as_str().into(),
                report.kind.id().into(),
                report.summary.as_str().into(),
                report.details.as_deref().into(),
                report.run.as_deref().into(),
                1_i64.into(),
                report.at.into(),
                report.at.into(),
                Status::Open.id().into(),
                Option::<i64>::None.into(),
                report.key.as_str().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(Recorded {
            problem: StoredProblem {
                id,
                project: report.project.clone(),
                kind: report.kind,
                summary: report.summary.clone(),
                details: report.details.clone(),
                run: report.run.clone(),
                count: 1,
                first_seen_at: report.at,
                last_seen_at: report.at,
                status: Status::Open,
                resolved_at: None,
            },
            created: true,
        })
    }

    async fn problems(
        &self,
        project: Option<&str>,
        status: Option<Status>,
    ) -> Result<Vec<StoredProblem>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(Problems::Table)
            // Open first ("open" sorts before "resolved"), then the newest report.
            .order_by(Problems::Status, Order::Asc)
            .order_by(Problems::LastSeenAt, Order::Desc)
            .order_by(Problems::Id, Order::Asc);
        if let Some(project) = project {
            select.and_where(Expr::col(Problems::Project).eq(project));
        }
        if let Some(status) = status {
            select.and_where(Expr::col(Problems::Status).eq(status.id()));
        }
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(problem_of)
            .collect()
    }

    async fn problem(&self, id: &str) -> Result<Option<StoredProblem>, StateError> {
        let mut conn = self.read().await?;
        load(&mut conn, id).await
    }

    async fn resolve_problem(&self, id: &str, at: i64) -> Result<bool, StateError> {
        let mut tx = self.write().await?;
        let mut update = Query::update();
        update
            .table(Problems::Table)
            .value(Problems::Status, Status::Resolved.id())
            .value(Problems::ResolvedAt, at)
            .and_where(Expr::col(Problems::Id).eq(id))
            .and_where(Expr::col(Problems::Status).eq(Status::Open.id()));
        let changed = exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(changed == 1)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use super::*;

    async fn store() -> (tempfile::TempDir, SqliteStateStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteStateStore::open(&dir.path().join("state.db"))
            .await
            .unwrap();
        (dir, store)
    }

    fn report(project: &str, kind: &str, summary: &str, at: i64) -> NewProblem {
        NewProblem::clean(project, kind, summary, None, Some("run-1"), at).unwrap()
    }

    #[tokio::test]
    async fn a_report_opens_a_problem_and_the_same_report_again_counts() {
        let (_dir, store) = store().await;
        let first = store
            .record_problem(&report("shop", "credential", "GitHub token expired.", 100))
            .await
            .unwrap();
        assert!(first.created);
        assert_eq!(
            (first.problem.count, first.problem.status),
            (1, Status::Open)
        );
        let again = store
            .record_problem(&report(
                "shop",
                "credential",
                "  github token  EXPIRED",
                250,
            ))
            .await
            .unwrap();
        assert!(!again.created);
        assert_eq!(again.problem.id, first.problem.id);
        assert_eq!(again.problem.count, 2);
        assert_eq!(again.problem.summary, "GitHub token expired.");
        assert_eq!(
            (again.problem.first_seen_at, again.problem.last_seen_at),
            (100, 250)
        );
        assert_eq!(store.problems(None, None).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn another_project_kind_or_summary_is_another_problem() {
        let (_dir, store) = store().await;
        for (project, kind, summary) in [
            ("shop", "credential", "token expired"),
            ("blog", "credential", "token expired"),
            ("shop", "tool_failure", "token expired"),
            ("shop", "credential", "token revoked"),
        ] {
            let recorded = store
                .record_problem(&report(project, kind, summary, 1))
                .await
                .unwrap();
            assert!(recorded.created, "{project} {kind} {summary}");
        }
        assert_eq!(store.problems(None, None).await.unwrap().len(), 4);
        assert_eq!(store.problems(Some("blog"), None).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_repeat_keeps_the_latest_details_and_run_and_never_loses_them() {
        let (_dir, store) = store().await;
        let with = NewProblem::clean(
            "shop",
            "missing_file",
            "no .env",
            Some("looked in /w"),
            Some("run-1"),
            1,
        )
        .unwrap();
        store.record_problem(&with).await.unwrap();
        let without =
            NewProblem::clean("shop", "missing_file", "no .env", None, Some("run-2"), 2).unwrap();
        let again = store.record_problem(&without).await.unwrap();
        assert_eq!(again.problem.details.as_deref(), Some("looked in /w"));
        assert_eq!(again.problem.run.as_deref(), Some("run-2"));
    }

    #[tokio::test]
    async fn resolving_closes_it_once_and_a_later_report_opens_a_new_problem() {
        let (_dir, store) = store().await;
        let first = store
            .record_problem(&report("shop", "environment", "no network", 1))
            .await
            .unwrap()
            .problem;
        assert!(store.resolve_problem(&first.id, 50).await.unwrap());
        assert!(
            !store.resolve_problem(&first.id, 60).await.unwrap(),
            "already resolved"
        );
        assert!(!store.resolve_problem("nope", 60).await.unwrap());
        let stored = store.problem(&first.id).await.unwrap().unwrap();
        assert_eq!(
            (stored.status, stored.resolved_at),
            (Status::Resolved, Some(50))
        );
        let again = store
            .record_problem(&report("shop", "environment", "no network", 70))
            .await
            .unwrap();
        assert!(again.created);
        assert_ne!(again.problem.id, first.id);
    }

    #[tokio::test]
    async fn the_list_has_the_open_ones_first_then_the_newest() {
        let (_dir, store) = store().await;
        let old = store
            .record_problem(&report("shop", "other", "old one", 1))
            .await
            .unwrap()
            .problem;
        store
            .record_problem(&report("shop", "other", "newer", 5))
            .await
            .unwrap();
        let newest = store
            .record_problem(&report("shop", "other", "newest", 9))
            .await
            .unwrap()
            .problem;
        store.resolve_problem(&newest.id, 10).await.unwrap();
        let listed = store.problems(None, None).await.unwrap();
        let summaries: Vec<&str> = listed.iter().map(|p| p.summary.as_str()).collect();
        assert_eq!(summaries, ["newer", "old one", "newest"]);
        let open = store.problems(None, Some(Status::Open)).await.unwrap();
        assert_eq!(open.len(), 2);
        assert!(open.iter().any(|p| p.id == old.id));
    }

    #[tokio::test]
    async fn two_stores_on_one_file_group_their_reports_into_one_problem() {
        // The MCP server and the daemon are two processes on the same file.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let a = SqliteStateStore::open(&path).await.unwrap();
        let b = SqliteStateStore::open(&path).await.unwrap();
        a.record_problem(&report("shop", "other", "boom", 1))
            .await
            .unwrap();
        let second = b
            .record_problem(&report("shop", "other", "boom", 2))
            .await
            .unwrap();
        assert!(!second.created);
        assert_eq!(a.problems(None, None).await.unwrap()[0].count, 2);
    }
}
