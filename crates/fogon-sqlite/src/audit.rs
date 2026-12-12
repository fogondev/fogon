//! [`AuditLog`] on the state database (migration 28), with every statement built by `sea-query`.

use async_trait::async_trait;
use fogon_core::work::application::{
    Actor, ActorKind, AuditEntry, AuditLog, AuditOutcome, AuditQuery, WorkError,
};
use fogon_core::work::domain::WorkspaceName;
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::sqlite::SqliteRow;

use crate::schema::AuditLog as Audit;
use crate::work::{
    SqliteWorkStore, corrupt, exec, fetch, from_state, int, opt_int, opt_text, text,
};

const COLUMNS: [Audit; 10] = [
    Audit::Id,
    Audit::At,
    Audit::Workspace,
    Audit::ActorKind,
    Audit::ActorId,
    Audit::ActorLabel,
    Audit::Action,
    Audit::Subject,
    Audit::Outcome,
    Audit::Status,
];

fn entry_from(row: &SqliteRow) -> Result<AuditEntry, WorkError> {
    let kind = text(row, "actor_kind")?;
    let kind = ActorKind::parse(&kind).ok_or_else(|| corrupt(&"unknown actor kind"))?;
    let workspace = opt_text(row, "workspace")?
        .map(|name| WorkspaceName::new(&name).map_err(|e| corrupt(&e)))
        .transpose()?;
    let outcome = match (text(row, "outcome")?.as_str(), opt_int(row, "status")?) {
        ("ok", _) => AuditOutcome::Ok,
        ("refused", Some(status)) => {
            AuditOutcome::Refused(u16::try_from(status).map_err(|e| corrupt(&e))?)
        }
        _ => return Err(corrupt(&"unknown audit outcome")),
    };
    Ok(AuditEntry {
        id: u64::try_from(int(row, "id")?).map_err(|e| corrupt(&e))?,
        at: int(row, "at")?,
        workspace,
        actor: Actor {
            kind,
            id: text(row, "actor_id")?,
            label: text(row, "actor_label")?,
        },
        action: text(row, "action")?,
        subject: text(row, "subject")?,
        outcome,
    })
}

#[async_trait]
impl AuditLog for SqliteWorkStore {
    async fn append(&self, entry: &AuditEntry) -> Result<(), WorkError> {
        let (outcome, status) = match entry.outcome {
            AuditOutcome::Ok => ("ok", None),
            AuditOutcome::Refused(status) => ("refused", Some(i64::from(status))),
        };
        let mut tx = self.state().write().await.map_err(from_state)?;
        // The next id is read inside the write transaction: nobody else appends in between.
        let mut last = Query::select();
        last.expr_as(Expr::col(Audit::Id).max(), sea_query::Alias::new("last"))
            .from(Audit::Table);
        let last = fetch(&mut tx, &last)
            .await?
            .first()
            .map(|row| opt_int(row, "last"))
            .transpose()?
            .flatten()
            .unwrap_or(0);
        let mut insert = Query::insert();
        insert
            .into_table(Audit::Table)
            .columns(COLUMNS)
            .values_panic([
                (last + 1).into(),
                entry.at.into(),
                entry.workspace.as_ref().map(ToString::to_string).into(),
                entry.actor.kind.as_str().into(),
                entry.actor.id.as_str().into(),
                entry.actor.label.as_str().into(),
                entry.action.as_str().into(),
                entry.subject.as_str().into(),
                outcome.into(),
                status.into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))
    }

    async fn list(&self, query: &AuditQuery) -> Result<Vec<AuditEntry>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut visible = Expr::col(Audit::Workspace).eq(query.workspace.as_str());
        if query.with_operator_level {
            visible = visible.or(Expr::col(Audit::Workspace).is_null());
        }
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(Audit::Table)
            .and_where(visible)
            .order_by(Audit::Id, Order::Desc)
            .limit(u64::from(query.limit));
        if let Some(before) = query.before {
            select.and_where(Expr::col(Audit::Id).lt(i64::try_from(before).unwrap_or(i64::MAX)));
        }
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(entry_from)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_sqlite_audit_log_passes_the_conformance_suite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let counter = std::sync::atomic::AtomicU32::new(0);
        fogon_core::work::testing::audit_conformance::run_all(|| {
            let n = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let path = dir.path().join(format!("audit-{n}.db"));
            async move { SqliteWorkStore::open(&path).await.expect("open") }
        })
        .await;
    }
}
