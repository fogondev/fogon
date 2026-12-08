//! [`ChatSessionStore`] on the state database: one chat session per project (migration 6).

use async_trait::async_trait;
use fogon_core::chat::application::{ChatSessionStore, StoredSession};
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::StateScope;
use sea_query::{Expr, ExprTrait, Order, Query};

use crate::db::{driver_error, exec, fetch, int, text};
use crate::schema::ChatSessions;
use crate::store::{SqliteStateStore, read_remote};

#[async_trait]
impl ChatSessionStore for SqliteStateStore {
    async fn put_chat_session(
        &self,
        scope: &StateScope,
        session: &StoredSession,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut delete = Query::delete();
        delete
            .from_table(ChatSessions::Table)
            .and_where(Expr::col(ChatSessions::Scope).eq(scope.as_str()))
            .and_where(Expr::col(ChatSessions::Project).eq(session.project.as_str()));
        exec(&mut tx, &delete).await?;
        let mut insert = Query::insert();
        insert
            .into_table(ChatSessions::Table)
            .columns([
                ChatSessions::Scope,
                ChatSessions::Project,
                ChatSessions::RemoteSessionId,
                ChatSessions::CosAgentId,
                ChatSessions::CreatedAt,
            ])
            .values_panic([
                scope.as_str().into(),
                session.project.as_str().into(),
                session.session.as_str().into(),
                session.cos_agent.as_str().into(),
                session.created_at.into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn chat_sessions(&self, scope: &StateScope) -> Result<Vec<StoredSession>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                ChatSessions::Project,
                ChatSessions::RemoteSessionId,
                ChatSessions::CosAgentId,
                ChatSessions::CreatedAt,
            ])
            .from(ChatSessions::Table)
            .and_where(Expr::col(ChatSessions::Scope).eq(scope.as_str()))
            .order_by(ChatSessions::Project, Order::Asc);
        let mut sessions = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            sessions.push(StoredSession {
                project: text(&row, "project")?,
                session: read_remote(&text(&row, "remote_session_id")?)?,
                cos_agent: read_remote(&text(&row, "cos_agent_id")?)?,
                created_at: int(&row, "created_at")?,
            });
        }
        Ok(sessions)
    }
}
