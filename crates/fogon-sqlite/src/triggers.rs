//! [`TriggerStore`] on the state database (migration 40, S13): the configuration of each trigger,
//! the secret that signs its webhook in a table of its own, and one row per delivery id a trigger
//! answered. Every statement is built by `sea-query`.

use async_trait::async_trait;
use fogon_core::work::application::{TriggerDelivery, TriggerStore, WorkError};
use fogon_core::work::domain::{
    AgentName, TicketId, Trigger, TriggerName, TriggerSource, WorkspaceName,
};
use sea_query::{Expr, ExprTrait, OnConflict, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteRow;

use crate::schema::{WorkTriggerDeliveries, WorkTriggerSecrets, WorkTriggers};
use crate::work::{SqliteWorkStore, corrupt, driver, exec, fetch, from_state, int, text};

/// Repositories and events are stored one per line: neither can hold a newline.
fn lines(items: &[String]) -> String {
    items.join("\n")
}

fn unlines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn trigger_of(row: &SqliteRow) -> Result<Trigger, WorkError> {
    Ok(Trigger {
        workspace: WorkspaceName::new(&text(row, "workspace")?).map_err(|e| corrupt(&e))?,
        name: TriggerName::new(&text(row, "name")?).map_err(|e| corrupt(&e))?,
        source: TriggerSource::parse(&text(row, "source")?).map_err(|e| corrupt(&e))?,
        agent: AgentName::new(&text(row, "agent")?).map_err(|e| corrupt(&e))?,
        project: text(row, "project")?,
        repos: unlines(&text(row, "repos")?),
        events: unlines(&text(row, "events")?),
        title: text(row, "title")?,
        body: text(row, "body")?,
        created_at: int(row, "created_at")?,
    })
}

const COLUMNS: [WorkTriggers; 10] = [
    WorkTriggers::Workspace,
    WorkTriggers::Name,
    WorkTriggers::Source,
    WorkTriggers::Agent,
    WorkTriggers::Project,
    WorkTriggers::Repos,
    WorkTriggers::Events,
    WorkTriggers::Title,
    WorkTriggers::Body,
    WorkTriggers::CreatedAt,
];

/// Writes the record of a delivery inside the step that makes its ticket: a second one of the
/// same id is a unique violation, which is a [`WorkError::Conflict`] and rolls the step back.
pub(crate) async fn record_delivery(
    conn: &mut SqliteConnection,
    delivery: &TriggerDelivery,
) -> Result<(), WorkError> {
    let mut insert = Query::insert();
    insert
        .into_table(WorkTriggerDeliveries::Table)
        .columns([
            WorkTriggerDeliveries::Workspace,
            WorkTriggerDeliveries::Trigger,
            WorkTriggerDeliveries::Delivery,
            WorkTriggerDeliveries::Ticket,
            WorkTriggerDeliveries::At,
        ])
        .values_panic([
            delivery.workspace.as_str().into(),
            delivery.trigger.as_str().into(),
            delivery.delivery.as_str().into(),
            delivery.ticket.as_str().into(),
            delivery.at.into(),
        ]);
    exec(conn, &insert).await.map(|_| ())
}

#[async_trait]
impl TriggerStore for SqliteWorkStore {
    async fn put_trigger(&self, trigger: &Trigger) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut insert = Query::insert();
        insert
            .into_table(WorkTriggers::Table)
            .columns(COLUMNS)
            .values_panic([
                trigger.workspace.as_str().into(),
                trigger.name.as_str().into(),
                trigger.source.as_str().into(),
                trigger.agent.as_str().into(),
                trigger.project.as_str().into(),
                lines(&trigger.repos).into(),
                lines(&trigger.events).into(),
                trigger.title.as_str().into(),
                trigger.body.as_str().into(),
                trigger.created_at.into(),
            ])
            .on_conflict(
                OnConflict::columns([WorkTriggers::Workspace, WorkTriggers::Name])
                    .update_columns([
                        WorkTriggers::Source,
                        WorkTriggers::Agent,
                        WorkTriggers::Project,
                        WorkTriggers::Repos,
                        WorkTriggers::Events,
                        WorkTriggers::Title,
                        WorkTriggers::Body,
                    ])
                    .to_owned(),
            );
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn trigger(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<Trigger>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(WorkTriggers::Table)
            .and_where(Expr::col(WorkTriggers::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggers::Name).eq(name.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(trigger_of)
            .transpose()
    }

    async fn triggers(&self, workspace: &WorkspaceName) -> Result<Vec<Trigger>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(COLUMNS)
            .from(WorkTriggers::Table)
            .and_where(Expr::col(WorkTriggers::Workspace).eq(workspace.as_str()))
            .order_by(WorkTriggers::Name, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(trigger_of)
            .collect()
    }

    async fn delete_trigger(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<bool, WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut secret = Query::delete();
        secret
            .from_table(WorkTriggerSecrets::Table)
            .and_where(Expr::col(WorkTriggerSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggerSecrets::Name).eq(name.as_str()));
        exec(&mut tx, &secret).await?;
        let mut deliveries = Query::delete();
        deliveries
            .from_table(WorkTriggerDeliveries::Table)
            .and_where(Expr::col(WorkTriggerDeliveries::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggerDeliveries::Trigger).eq(name.as_str()));
        exec(&mut tx, &deliveries).await?;
        let mut delete = Query::delete();
        delete
            .from_table(WorkTriggers::Table)
            .and_where(Expr::col(WorkTriggers::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggers::Name).eq(name.as_str()));
        let removed = exec(&mut tx, &delete).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(removed > 0)
    }

    async fn delete_triggers_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<u64, WorkError> {
        let mut found = Query::select();
        found
            .column(WorkTriggers::Name)
            .from(WorkTriggers::Table)
            .and_where(Expr::col(WorkTriggers::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggers::Agent).eq(agent.as_str()));
        let names: Vec<String> = {
            let mut conn = self.state().read().await.map_err(from_state)?;
            fetch(&mut conn, &found)
                .await?
                .iter()
                .map(|row| text(row, "name"))
                .collect::<Result<_, _>>()?
        };
        let mut gone = 0;
        for name in names {
            let name = TriggerName::new(&name).map_err(|e| corrupt(&e))?;
            if self.delete_trigger(workspace, &name).await? {
                gone += 1;
            }
        }
        Ok(gone)
    }

    async fn put_webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        secret: &str,
    ) -> Result<(), WorkError> {
        let mut tx = self.state().write().await.map_err(from_state)?;
        let mut known = Query::select();
        known
            .expr(Expr::val(1))
            .from(WorkTriggers::Table)
            .and_where(Expr::col(WorkTriggers::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggers::Name).eq(name.as_str()))
            .limit(1);
        if fetch(&mut tx, &known).await?.is_empty() {
            return Err(WorkError::NotFound {
                kind: "trigger",
                id: fogon_core::shared::domain::quote(name.as_str()),
            });
        }
        let mut insert = Query::insert();
        insert
            .into_table(WorkTriggerSecrets::Table)
            .columns([
                WorkTriggerSecrets::Workspace,
                WorkTriggerSecrets::Name,
                WorkTriggerSecrets::Secret,
                WorkTriggerSecrets::UpdatedAt,
            ])
            .values_panic([
                workspace.as_str().into(),
                name.as_str().into(),
                secret.into(),
                0_i64.into(),
            ])
            .on_conflict(
                OnConflict::columns([WorkTriggerSecrets::Workspace, WorkTriggerSecrets::Name])
                    .update_column(WorkTriggerSecrets::Secret)
                    .to_owned(),
            );
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<String>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .column(WorkTriggerSecrets::Secret)
            .from(WorkTriggerSecrets::Table)
            .and_where(Expr::col(WorkTriggerSecrets::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggerSecrets::Name).eq(name.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(|row| text(row, "secret"))
            .transpose()
    }

    async fn delivered(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        delivery: &str,
    ) -> Result<Option<TicketId>, WorkError> {
        let mut conn = self.state().read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .column(WorkTriggerDeliveries::Ticket)
            .from(WorkTriggerDeliveries::Table)
            .and_where(Expr::col(WorkTriggerDeliveries::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkTriggerDeliveries::Trigger).eq(name.as_str()))
            .and_where(Expr::col(WorkTriggerDeliveries::Delivery).eq(delivery));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(|row| text(row, "ticket").map(TicketId::new))
            .transpose()
    }
}
