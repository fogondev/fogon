//! [`AuthStore`] on the state database (migration 21): the tokens as hashes and the registry of
//! runtimes, with every statement built by `sea-query` (D8, D129).
//!
//! A write is one `BEGIN IMMEDIATE` transaction, so a registration token is spent by exactly one
//! caller and a runtime name is checked and taken with no other writer in between.

use async_trait::async_trait;
use fogon_core::work::application::{AuthStore, RuntimeRecord, TokenKind, TokenRecord, WorkError};
use fogon_core::work::domain::WorkspaceName;
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::sqlite::SqliteRow;

use crate::schema::{AuthTokens, OrchRuntimes, Workspaces};
use crate::work::{
    SqliteWorkStore, corrupt, exec, fetch, from_state, int, opt_int, opt_text, small, text,
};

/// Lists are stored in one text column, split by the unit separator (validation refuses control
/// characters in a name, so it never appears inside one).
const SEP: char = '\u{1f}';

const TOKEN_COLUMNS: [AuthTokens; 10] = [
    AuthTokens::Id,
    AuthTokens::Kind,
    AuthTokens::Label,
    AuthTokens::Hash,
    AuthTokens::Runtime,
    AuthTokens::Workspace,
    AuthTokens::CreatedAt,
    AuthTokens::ExpiresAt,
    AuthTokens::UsedAt,
    AuthTokens::RevokedAt,
];

const RUNTIME_COLUMNS: [OrchRuntimes; 11] = [
    OrchRuntimes::Id,
    OrchRuntimes::Name,
    OrchRuntimes::Labels,
    OrchRuntimes::Providers,
    OrchRuntimes::Launchers,
    OrchRuntimes::Capacity,
    OrchRuntimes::Workspace,
    OrchRuntimes::RegisteredAt,
    OrchRuntimes::LastSeenAt,
    OrchRuntimes::DeregisteredAt,
    OrchRuntimes::PublicKey,
];

fn workspace_of(row: &SqliteRow, column: &str) -> Result<WorkspaceName, WorkError> {
    WorkspaceName::new(&text(row, column)?).map_err(|e| corrupt(&e))
}

fn token_from(row: &SqliteRow) -> Result<TokenRecord, WorkError> {
    let kind = text(row, "kind")?;
    let kind = TokenKind::parse(&kind).ok_or_else(|| corrupt(&"unknown token kind"))?;
    // A NULL workspace is the operator's, and only the operator's.
    let workspace = opt_text(row, "workspace")?
        .map(|name| WorkspaceName::new(&name).map_err(|e| corrupt(&e)))
        .transpose()?;
    if workspace.is_none() != (kind == TokenKind::Operator) {
        return Err(corrupt(&"a token without a workspace is not an operator's"));
    }
    Ok(TokenRecord {
        id: text(row, "id")?,
        kind,
        label: text(row, "label")?,
        hash: text(row, "hash")?,
        runtime: opt_text(row, "runtime")?,
        workspace,
        created_at: int(row, "created_at")?,
        expires_at: opt_int(row, "expires_at")?,
        used_at: opt_int(row, "used_at")?,
        revoked_at: opt_int(row, "revoked_at")?,
    })
}

fn list(row: &SqliteRow, column: &str) -> Result<Vec<String>, WorkError> {
    let joined = text(row, column)?;
    Ok(if joined.is_empty() {
        Vec::new()
    } else {
        joined.split(SEP).map(str::to_owned).collect()
    })
}

fn runtime_from(row: &SqliteRow) -> Result<RuntimeRecord, WorkError> {
    Ok(RuntimeRecord {
        id: text(row, "id")?,
        name: text(row, "name")?,
        labels: list(row, "labels")?,
        providers: list(row, "providers")?,
        launchers: list(row, "launchers")?,
        capacity: small(row, "capacity")?,
        workspace: workspace_of(row, "workspace")?,
        registered_at: int(row, "registered_at")?,
        last_seen_at: int(row, "last_seen_at")?,
        public_key: opt_text(row, "public_key")?,
        deregistered_at: opt_int(row, "deregistered_at")?,
    })
}

fn joined(items: &[String]) -> String {
    items.join(&SEP.to_string())
}

#[async_trait]
impl AuthStore for SqliteWorkStore {
    async fn workspace_exists(&self, name: &WorkspaceName) -> Result<bool, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .column(Workspaces::Name)
            .from(Workspaces::Table)
            .and_where(Expr::col(Workspaces::Name).eq(name.as_str()));
        Ok(!fetch(&mut conn, &select).await?.is_empty())
    }

    async fn insert_token(&self, token: &TokenRecord) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut insert = Query::insert();
        insert
            .into_table(AuthTokens::Table)
            .columns(TOKEN_COLUMNS)
            .values_panic([
                token.id.as_str().into(),
                token.kind.as_str().into(),
                token.label.as_str().into(),
                token.hash.as_str().into(),
                token.runtime.clone().into(),
                token.workspace.as_ref().map(ToString::to_string).into(),
                token.created_at.into(),
                token.expires_at.into(),
                token.used_at.into(),
                token.revoked_at.into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))
    }

    async fn token_by_hash(&self, hash: &str) -> Result<Option<TokenRecord>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(TOKEN_COLUMNS)
            .from(AuthTokens::Table)
            .and_where(Expr::col(AuthTokens::Hash).eq(hash));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(token_from)
            .transpose()
    }

    async fn token(&self, id: &str) -> Result<Option<TokenRecord>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(TOKEN_COLUMNS)
            .from(AuthTokens::Table)
            .and_where(Expr::col(AuthTokens::Id).eq(id));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(token_from)
            .transpose()
    }

    async fn consume_registration(&self, id: &str, now: i64) -> Result<bool, WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut update = Query::update();
        update
            .table(AuthTokens::Table)
            .value(AuthTokens::UsedAt, now)
            .and_where(Expr::col(AuthTokens::Id).eq(id))
            .and_where(Expr::col(AuthTokens::Kind).eq(TokenKind::Registration.as_str()))
            .and_where(Expr::col(AuthTokens::UsedAt).is_null())
            .and_where(Expr::col(AuthTokens::RevokedAt).is_null())
            .and_where(
                Expr::col(AuthTokens::ExpiresAt)
                    .is_null()
                    .or(Expr::col(AuthTokens::ExpiresAt).gt(now)),
            );
        let changed = exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(changed == 1)
    }

    async fn register_runtime(
        &self,
        token_id: &str,
        runtime: &RuntimeRecord,
        now: i64,
    ) -> Result<bool, WorkError> {
        // One transaction: the name is checked, the token spent and the runtime added together.
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut taken = Query::select();
        taken
            .column(OrchRuntimes::Id)
            .from(OrchRuntimes::Table)
            .and_where(Expr::col(OrchRuntimes::Name).eq(runtime.name.as_str()))
            .and_where(Expr::col(OrchRuntimes::DeregisteredAt).is_null());
        if !fetch(&mut tx, &taken).await?.is_empty() {
            return Err(WorkError::Conflict("the runtime name is taken".to_owned()));
        }
        let mut spend = Query::update();
        spend
            .table(AuthTokens::Table)
            .value(AuthTokens::UsedAt, now)
            .and_where(Expr::col(AuthTokens::Id).eq(token_id))
            .and_where(Expr::col(AuthTokens::Kind).eq(TokenKind::Registration.as_str()))
            .and_where(Expr::col(AuthTokens::UsedAt).is_null())
            .and_where(Expr::col(AuthTokens::RevokedAt).is_null())
            .and_where(
                Expr::col(AuthTokens::ExpiresAt)
                    .is_null()
                    .or(Expr::col(AuthTokens::ExpiresAt).gt(now)),
            );
        if exec(&mut tx, &spend).await? != 1 {
            return Ok(false);
        }
        let mut insert = Query::insert();
        insert
            .into_table(OrchRuntimes::Table)
            .columns(RUNTIME_COLUMNS)
            .values_panic([
                runtime.id.as_str().into(),
                runtime.name.as_str().into(),
                joined(&runtime.labels).into(),
                joined(&runtime.providers).into(),
                joined(&runtime.launchers).into(),
                i64::from(runtime.capacity).into(),
                runtime.workspace.as_str().into(),
                runtime.registered_at.into(),
                runtime.last_seen_at.into(),
                runtime.deregistered_at.into(),
                runtime.public_key.clone().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(true)
    }

    async fn revoke_token(&self, id: &str, now: i64) -> Result<bool, WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut update = Query::update();
        update
            .table(AuthTokens::Table)
            .value(AuthTokens::RevokedAt, now)
            .and_where(Expr::col(AuthTokens::Id).eq(id))
            .and_where(Expr::col(AuthTokens::RevokedAt).is_null());
        let changed = exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(changed == 1)
    }

    async fn revoke_runtime_tokens(&self, runtime_id: &str, now: i64) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut update = Query::update();
        update
            .table(AuthTokens::Table)
            .value(AuthTokens::RevokedAt, now)
            .and_where(Expr::col(AuthTokens::Runtime).eq(runtime_id))
            .and_where(Expr::col(AuthTokens::RevokedAt).is_null());
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))
    }

    async fn insert_runtime(&self, runtime: &RuntimeRecord) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut taken = Query::select();
        taken
            .column(OrchRuntimes::Id)
            .from(OrchRuntimes::Table)
            .and_where(Expr::col(OrchRuntimes::Name).eq(runtime.name.as_str()))
            .and_where(Expr::col(OrchRuntimes::DeregisteredAt).is_null());
        if !fetch(&mut tx, &taken).await?.is_empty() {
            return Err(WorkError::Conflict("the runtime name is taken".to_owned()));
        }
        let mut insert = Query::insert();
        insert
            .into_table(OrchRuntimes::Table)
            .columns(RUNTIME_COLUMNS)
            .values_panic([
                runtime.id.as_str().into(),
                runtime.name.as_str().into(),
                joined(&runtime.labels).into(),
                joined(&runtime.providers).into(),
                joined(&runtime.launchers).into(),
                i64::from(runtime.capacity).into(),
                runtime.workspace.as_str().into(),
                runtime.registered_at.into(),
                runtime.last_seen_at.into(),
                runtime.deregistered_at.into(),
                runtime.public_key.clone().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))
    }

    async fn runtime(&self, id: &str) -> Result<Option<RuntimeRecord>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(RUNTIME_COLUMNS)
            .from(OrchRuntimes::Table)
            .and_where(Expr::col(OrchRuntimes::Id).eq(id));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(runtime_from)
            .transpose()
    }

    async fn runtimes(&self) -> Result<Vec<RuntimeRecord>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(RUNTIME_COLUMNS)
            .from(OrchRuntimes::Table)
            .and_where(Expr::col(OrchRuntimes::DeregisteredAt).is_null())
            .order_by(OrchRuntimes::Name, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(runtime_from)
            .collect()
    }

    async fn touch_runtime(&self, id: &str, now: i64) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut update = Query::update();
        update
            .table(OrchRuntimes::Table)
            .value(OrchRuntimes::LastSeenAt, now)
            .and_where(Expr::col(OrchRuntimes::Id).eq(id));
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))
    }

    async fn set_runtime_key(&self, id: &str, public_key: &str) -> Result<bool, WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut update = Query::update();
        update
            .table(OrchRuntimes::Table)
            .value(OrchRuntimes::PublicKey, public_key)
            .and_where(Expr::col(OrchRuntimes::Id).eq(id))
            .and_where(Expr::col(OrchRuntimes::DeregisteredAt).is_null());
        let changed = exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(changed == 1)
    }

    async fn deregister_runtime(&self, id: &str, now: i64) -> Result<bool, WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut update = Query::update();
        update
            .table(OrchRuntimes::Table)
            .value(OrchRuntimes::DeregisteredAt, now)
            .and_where(Expr::col(OrchRuntimes::Id).eq(id))
            .and_where(Expr::col(OrchRuntimes::DeregisteredAt).is_null());
        let changed = exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(changed == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_sqlite_auth_store_passes_the_conformance_suite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let counter = std::sync::atomic::AtomicU32::new(0);
        fogon_core::work::testing::auth_conformance::run_all(|| {
            let n = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let path = dir.path().join(format!("auth-{n}.db"));
            async move { SqliteWorkStore::open(&path).await.expect("open") }
        })
        .await;
    }
}
