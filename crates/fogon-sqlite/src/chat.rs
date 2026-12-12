//! [`SkillStore`] on the state database: the skills the agents load, by task (migration 19), and
//! the tasks of each chat.

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::{RemoteId, StateScope};
use fogon_core::perspective::application::SkillStore;
use fogon_core::perspective::domain::NewSkillLoad;
use sea_query::{Expr, ExprTrait, JoinType, OnConflict, Order, Query};

use crate::db::{driver_error, exec, fetch, text};
use crate::schema::{ChatTasks, SkillLoads};
use crate::store::SqliteStateStore;

#[async_trait]
impl SkillStore for SqliteStateStore {
    async fn record_skill_load(&self, load: &NewSkillLoad) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut insert = Query::insert();
        insert
            .into_table(SkillLoads::Table)
            .columns([
                SkillLoads::Project,
                SkillLoads::Task,
                SkillLoads::Skill,
                SkillLoads::LoadedAt,
            ])
            .values_panic([
                load.project.as_str().into(),
                load.task.as_str().into(),
                load.skill.as_str().into(),
                load.at.into(),
            ])
            .on_conflict(
                OnConflict::columns([SkillLoads::Project, SkillLoads::Task, SkillLoads::Skill])
                    .do_nothing()
                    .to_owned(),
            );
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn bind_chat_task(
        &self,
        scope: &StateScope,
        session: &RemoteId,
        task: &RemoteId,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut insert = Query::insert();
        insert
            .into_table(ChatTasks::Table)
            .columns([
                ChatTasks::Scope,
                ChatTasks::RemoteSessionId,
                ChatTasks::TaskId,
            ])
            .values_panic([
                scope.as_str().into(),
                session.as_str().into(),
                task.as_str().into(),
            ])
            .on_conflict(
                OnConflict::columns([ChatTasks::Scope, ChatTasks::TaskId])
                    .do_nothing()
                    .to_owned(),
            );
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn chat_skills(
        &self,
        scope: &StateScope,
        session: &RemoteId,
    ) -> Result<Vec<String>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .column((SkillLoads::Table, SkillLoads::Skill))
            .from(SkillLoads::Table)
            .join(
                JoinType::InnerJoin,
                ChatTasks::Table,
                Expr::col((ChatTasks::Table, ChatTasks::TaskId))
                    .equals((SkillLoads::Table, SkillLoads::Task)),
            )
            .and_where(Expr::col((ChatTasks::Table, ChatTasks::Scope)).eq(scope.as_str()))
            .and_where(
                Expr::col((ChatTasks::Table, ChatTasks::RemoteSessionId)).eq(session.as_str()),
            )
            .group_by_col((SkillLoads::Table, SkillLoads::Skill))
            .order_by_expr(
                Expr::col((SkillLoads::Table, SkillLoads::LoadedAt)).min(),
                Order::Asc,
            )
            .order_by((SkillLoads::Table, SkillLoads::Skill), Order::Asc);
        let mut skills = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            skills.push(text(&row, "skill")?);
        }
        Ok(skills)
    }
}
