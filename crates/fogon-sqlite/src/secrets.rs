//! [`SecretStore`] on the state database (migration 29): the armored ciphertext of each secret
//! for each runtime that may read it, never a plaintext, with every statement built by
//! `sea-query`. A write replaces the whole set of a secret in one transaction.

use std::collections::BTreeMap;

use async_trait::async_trait;
use fogon_core::work::application::{SecretStore, WorkError};
use fogon_core::work::domain::{RunSecret, SecretName, SecretScope, SecretSummary, WorkspaceName};
use sea_query::{Expr, ExprTrait, Order, Query};
use sqlx::sqlite::SqliteRow;

use crate::schema::OrchSecrets;
use crate::work::{SqliteWorkStore, corrupt, exec, fetch, from_state, int, text};

fn scope_of(row: &SqliteRow) -> Result<SecretScope, WorkError> {
    SecretScope::parse(&text(row, "scope")?).map_err(|e| corrupt(&e))
}

fn name_of(row: &SqliteRow) -> Result<SecretName, WorkError> {
    SecretName::new(&text(row, "name")?).map_err(|e| corrupt(&e))
}

#[async_trait]
impl SecretStore for SqliteWorkStore {
    async fn put_secret(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
        ciphertexts: &BTreeMap<String, String>,
        now: i64,
    ) -> Result<SecretSummary, WorkError> {
        let scope_text = scope.to_string();
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut known = Query::select();
        known
            .column(OrchSecrets::CreatedAt)
            .from(OrchSecrets::Table)
            .and_where(Expr::col(OrchSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(OrchSecrets::Scope).eq(scope_text.as_str()))
            .and_where(Expr::col(OrchSecrets::Name).eq(name.as_str()));
        let created_at = fetch(&mut tx, &known)
            .await?
            .iter()
            .map(|row| int(row, "created_at"))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .min()
            .unwrap_or(now);
        let mut clear = Query::delete();
        clear
            .from_table(OrchSecrets::Table)
            .and_where(Expr::col(OrchSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(OrchSecrets::Scope).eq(scope_text.as_str()))
            .and_where(Expr::col(OrchSecrets::Name).eq(name.as_str()));
        exec(&mut tx, &clear).await?;
        for (runtime, ciphertext) in ciphertexts {
            let mut insert = Query::insert();
            insert
                .into_table(OrchSecrets::Table)
                .columns([
                    OrchSecrets::Workspace,
                    OrchSecrets::Scope,
                    OrchSecrets::Name,
                    OrchSecrets::Runtime,
                    OrchSecrets::Ciphertext,
                    OrchSecrets::CreatedAt,
                    OrchSecrets::UpdatedAt,
                ])
                .values_panic([
                    workspace.as_str().into(),
                    scope_text.as_str().into(),
                    name.as_str().into(),
                    runtime.as_str().into(),
                    ciphertext.as_str().into(),
                    created_at.into(),
                    now.into(),
                ]);
            exec(&mut tx, &insert).await?;
        }
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(SecretSummary {
            scope: scope.clone(),
            name: name.clone(),
            runtimes: ciphertexts.keys().cloned().collect(),
            created_at,
            updated_at: now,
        })
    }

    async fn secrets(&self, workspace: &WorkspaceName) -> Result<Vec<SecretSummary>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        // The ciphertext column is never selected: a list has no use for it.
        let mut select = Query::select();
        select
            .columns([
                OrchSecrets::Scope,
                OrchSecrets::Name,
                OrchSecrets::Runtime,
                OrchSecrets::CreatedAt,
                OrchSecrets::UpdatedAt,
            ])
            .from(OrchSecrets::Table)
            .and_where(Expr::col(OrchSecrets::Workspace).eq(workspace.as_str()))
            .order_by(OrchSecrets::Scope, Order::Asc)
            .order_by(OrchSecrets::Name, Order::Asc)
            .order_by(OrchSecrets::Runtime, Order::Asc);
        let mut found: Vec<SecretSummary> = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            let (scope, name) = (scope_of(&row)?, name_of(&row)?);
            let runtime = text(&row, "runtime")?;
            let (created, updated) = (int(&row, "created_at")?, int(&row, "updated_at")?);
            match found.last_mut() {
                Some(last) if last.scope == scope && last.name == name => {
                    last.runtimes.push(runtime);
                    last.created_at = Ord::min(last.created_at, created);
                    last.updated_at = Ord::max(last.updated_at, updated);
                }
                _ => found.push(SecretSummary {
                    scope,
                    name,
                    runtimes: vec![runtime],
                    created_at: created,
                    updated_at: updated,
                }),
            }
        }
        Ok(found)
    }

    async fn delete_secret(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
    ) -> Result<bool, WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut delete = Query::delete();
        delete
            .from_table(OrchSecrets::Table)
            .and_where(Expr::col(OrchSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(OrchSecrets::Scope).eq(scope.to_string()))
            .and_where(Expr::col(OrchSecrets::Name).eq(name.as_str()));
        let removed = exec(&mut tx, &delete).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))?;
        Ok(removed > 0)
    }

    async fn delete_scope(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
    ) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut delete = Query::delete();
        delete
            .from_table(OrchSecrets::Table)
            .and_where(Expr::col(OrchSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(OrchSecrets::Scope).eq(scope.to_string()));
        exec(&mut tx, &delete).await?;
        tx.commit().await.map_err(|e| crate::work::driver(&e))
    }

    async fn secrets_for(
        &self,
        workspace: &WorkspaceName,
        scopes: &[SecretScope],
        runtime: &str,
    ) -> Result<Vec<RunSecret>, WorkError> {
        if scopes.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = self.state().read().await.map_err(from_state)?;
        let wanted: Vec<String> = scopes.iter().map(ToString::to_string).collect();
        // Every row of the scopes, then the asking runtime's own is kept: another runtime's
        // ciphertext is read from the database but never leaves this function.
        let mut select = Query::select();
        select
            .columns([
                OrchSecrets::Scope,
                OrchSecrets::Name,
                OrchSecrets::Runtime,
                OrchSecrets::Ciphertext,
            ])
            .from(OrchSecrets::Table)
            .and_where(Expr::col(OrchSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(OrchSecrets::Scope).is_in(wanted))
            .order_by(OrchSecrets::Scope, Order::Asc)
            .order_by(OrchSecrets::Name, Order::Asc);
        let mut found: Vec<RunSecret> = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            let (scope, name) = (scope_of(&row)?, name_of(&row)?);
            let own = text(&row, "runtime")? == runtime;
            let ciphertext = if own {
                Some(text(&row, "ciphertext")?)
            } else {
                None
            };
            match found.last_mut() {
                Some(last) if last.scope == scope && last.name == name => {
                    if own {
                        last.ciphertext = ciphertext;
                    }
                }
                _ => found.push(RunSecret {
                    scope,
                    name,
                    ciphertext,
                }),
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_sqlite_secret_store_passes_the_conformance_suite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let counter = std::sync::atomic::AtomicU32::new(0);
        fogon_core::work::testing::secrets_conformance::run_all(|| {
            let n = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let path = dir.path().join(format!("secrets-{n}.db"));
            async move { SqliteWorkStore::open(&path).await.expect("open") }
        })
        .await;
    }
}
