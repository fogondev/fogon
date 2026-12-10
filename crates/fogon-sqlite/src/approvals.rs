//! [`ApprovalStore`] on the state database: one row per approval card (migration 15). Every value
//! is a bound parameter. Only the validated subject of a refusal is kept.

use async_trait::async_trait;
use fogon_core::approval::application::{ApprovalStore, NewRefusal, Recorded, Status, StoredCard};
use fogon_core::approval::domain::Kind;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::StateScope;
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteRow;

use crate::db::{driver_error, exec, fetch, int, opt_int, opt_text, text};
use crate::schema::ApprovalCards;
use crate::store::{SqliteStateStore, corrupt};

const COLUMNS: [ApprovalCards; 13] = [
    ApprovalCards::Id,
    ApprovalCards::Station,
    ApprovalCards::Role,
    ApprovalCards::Issue,
    ApprovalCards::Run,
    ApprovalCards::Kind,
    ApprovalCards::Subject,
    ApprovalCards::Allowable,
    ApprovalCards::Count,
    ApprovalCards::RefusedAt,
    ApprovalCards::Status,
    ApprovalCards::DecidedAt,
    ApprovalCards::InstalledAt,
];

fn card_of(row: &SqliteRow) -> Result<StoredCard, StateError> {
    let kind = text(row, "kind")?;
    let status = text(row, "status")?;
    Ok(StoredCard {
        id: text(row, "id")?,
        station: text(row, "station")?,
        role: text(row, "role")?,
        issue: opt_text(row, "issue")?,
        run: text(row, "run")?,
        kind: Kind::parse(&kind).ok_or_else(|| corrupt("approval kind", &kind, "unknown"))?,
        subject: opt_text(row, "subject")?,
        allowable: int(row, "allowable")? != 0,
        count: u32::try_from(int(row, "count")?).map_err(|e| corrupt("approval count", "", e))?,
        refused_at: int(row, "refused_at")?,
        status: Status::parse(&status)
            .ok_or_else(|| corrupt("approval status", &status, "unknown"))?,
        decided_at: opt_int(row, "decided_at")?,
        installed_at: opt_int(row, "installed_at")?,
    })
}

async fn load(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    id: &str,
) -> Result<Option<StoredCard>, StateError> {
    let mut select = Query::select();
    select
        .columns(COLUMNS)
        .from(ApprovalCards::Table)
        .and_where(Expr::col(ApprovalCards::Scope).eq(scope.as_str()))
        .and_where(Expr::col(ApprovalCards::Id).eq(id));
    let rows = fetch(conn, &select).await?;
    rows.first().map(card_of).transpose()
}

#[async_trait]
impl ApprovalStore for SqliteStateStore {
    #[allow(clippy::too_many_lines)] // select, count or insert, in one transaction
    async fn record_refusal(
        &self,
        scope: &StateScope,
        refusal: &NewRefusal,
        day_start: i64,
        count: bool,
    ) -> Result<Recorded, StateError> {
        let mut tx = self.write().await?;
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(ApprovalCards::Table)
            .and_where(Expr::col(ApprovalCards::Scope).eq(scope.as_str()))
            .and_where(Expr::col(ApprovalCards::Station).eq(refusal.station.as_str()))
            .and_where(Expr::col(ApprovalCards::Kind).eq(refusal.kind.id()))
            // The day's card, or a card allowed and not yet installed (the guard still refuses
            // until the human reinstalls, which is no new card).
            .and_where(
                Expr::col(ApprovalCards::RefusedAt)
                    .gte(day_start)
                    .or(Expr::col(ApprovalCards::Status)
                        .eq(Status::Allowed.id())
                        .and(Expr::col(ApprovalCards::InstalledAt).is_null())),
            )
            .order_by(ApprovalCards::RefusedAt, Order::Desc)
            .limit(1);
        match refusal.subject.as_deref() {
            Some(subject) => select.and_where(Expr::col(ApprovalCards::Subject).eq(subject)),
            None => select.and_where(Expr::col(ApprovalCards::Subject).is_null()),
        };
        let rows = fetch(&mut tx, &select).await?;
        if let Some(found) = rows.first() {
            let mut card = card_of(found)?;
            if count {
                let mut update = Query::update();
                let refused_at = std::cmp::max(refusal.at, card.refused_at);
                update
                    .table(ApprovalCards::Table)
                    .value(ApprovalCards::Count, i64::from(card.count) + 1)
                    .value(ApprovalCards::RefusedAt, refused_at)
                    .value(ApprovalCards::Run, refusal.run.as_str())
                    .and_where(Expr::col(ApprovalCards::Scope).eq(scope.as_str()))
                    .and_where(Expr::col(ApprovalCards::Id).eq(card.id.as_str()));
                exec(&mut tx, &update).await?;
                card.count += 1;
                card.refused_at = refused_at;
                card.run.clone_from(&refusal.run);
            }
            tx.commit().await.map_err(|e| driver_error(&e))?;
            return Ok(Recorded {
                card,
                created: false,
            });
        }
        let id = crate::store::new_id()?.to_string();
        let mut insert = Query::insert();
        insert
            .into_table(ApprovalCards::Table)
            .columns(COLUMNS.iter().copied().chain([ApprovalCards::Scope]))
            .values_panic([
                id.as_str().into(),
                refusal.station.as_str().into(),
                refusal.role.as_str().into(),
                refusal.issue.as_deref().into(),
                refusal.run.as_str().into(),
                refusal.kind.id().into(),
                refusal.subject.as_deref().into(),
                i64::from(refusal.allowable).into(),
                1_i64.into(),
                refusal.at.into(),
                Status::Open.id().into(),
                Option::<i64>::None.into(),
                Option::<i64>::None.into(),
                scope.as_str().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(Recorded {
            card: StoredCard {
                id,
                station: refusal.station.clone(),
                role: refusal.role.clone(),
                issue: refusal.issue.clone(),
                run: refusal.run.clone(),
                kind: refusal.kind,
                subject: refusal.subject.clone(),
                allowable: refusal.allowable,
                count: 1,
                refused_at: refusal.at,
                status: Status::Open,
                decided_at: None,
                installed_at: None,
            },
            created: true,
        })
    }

    async fn cards(
        &self,
        scope: &StateScope,
        status: Option<Status>,
    ) -> Result<Vec<StoredCard>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(ApprovalCards::Table)
            .and_where(Expr::col(ApprovalCards::Scope).eq(scope.as_str()))
            .order_by(ApprovalCards::RefusedAt, Order::Desc)
            .order_by(ApprovalCards::Id, Order::Asc);
        if let Some(status) = status {
            select.and_where(Expr::col(ApprovalCards::Status).eq(status.id()));
        }
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(card_of)
            .collect()
    }

    async fn card(&self, scope: &StateScope, id: &str) -> Result<Option<StoredCard>, StateError> {
        let mut conn = self.read().await?;
        load(&mut conn, scope, id).await
    }

    async fn decide_card(
        &self,
        scope: &StateScope,
        id: &str,
        to: Status,
        at: i64,
    ) -> Result<bool, StateError> {
        let mut tx = self.write().await?;
        let mut update = Query::update();
        update
            .table(ApprovalCards::Table)
            .value(ApprovalCards::Status, to.id())
            .value(ApprovalCards::DecidedAt, at)
            .and_where(Expr::col(ApprovalCards::Scope).eq(scope.as_str()))
            .and_where(Expr::col(ApprovalCards::Id).eq(id))
            .and_where(Expr::col(ApprovalCards::Status).eq(Status::Open.id()));
        let changed = exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(changed == 1)
    }

    async fn mark_installed(
        &self,
        scope: &StateScope,
        id: &str,
        at: i64,
    ) -> Result<bool, StateError> {
        let mut tx = self.write().await?;
        let Some(card) = load(&mut tx, scope, id).await? else {
            return Ok(false);
        };
        if card.status != Status::Allowed {
            return Ok(false);
        }
        if card.installed_at.is_none() {
            let mut update = Query::update();
            update
                .table(ApprovalCards::Table)
                .value(ApprovalCards::InstalledAt, at)
                .and_where(Expr::col(ApprovalCards::Scope).eq(scope.as_str()))
                .and_where(Expr::col(ApprovalCards::Id).eq(id))
                .and_where(Expr::col(ApprovalCards::InstalledAt).is_null());
            exec(&mut tx, &update).await?;
        }
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(true)
    }
}
