//! [`DeclarativeTarget`] over HTTP: what `fogon apply` and `fogon export` read and write on a
//! remote orchestrator, in the workspace the client names.

use async_trait::async_trait;
use fogon_core::factory::application::DeclarativeTarget;
use fogon_core::work::application::{AgentOverrides, WorkError};
use fogon_core::work::domain::{Agent, AgentName, Project, Trigger};

use crate::UserClient;

#[async_trait]
impl DeclarativeTarget for UserClient {
    async fn agents(&self) -> Result<Vec<Agent>, WorkError> {
        UserClient::agents(self).await
    }

    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        UserClient::projects(self).await
    }

    async fn assigned(&self, project: &str) -> Result<Vec<AgentName>, WorkError> {
        Ok(self
            .project_agents(project)
            .await?
            .into_iter()
            .map(|agent| agent.name)
            .collect())
    }

    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError> {
        Ok(!UserClient::tickets(self, project, None, 1)
            .await?
            .is_empty())
    }

    async fn create_agent(
        &self,
        name: &AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError> {
        UserClient::create_agent(self, name, template, overrides).await
    }

    async fn edit_agent(&self, agent: &Agent) -> Result<(), WorkError> {
        UserClient::edit_agent(self, agent).await.map(|_| ())
    }

    async fn apply_project(&self, project: Project) -> Result<(), WorkError> {
        UserClient::apply_project(self, &project).await.map(|_| ())
    }

    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        UserClient::assign_agent(self, project, agent).await
    }

    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        UserClient::unassign_agent(self, project, agent).await
    }

    async fn set_default_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        UserClient::set_default_agent(self, project, agent)
            .await
            .map(|_| ())
    }

    fn keeps_triggers(&self) -> bool {
        true
    }

    async fn triggers(&self) -> Result<Vec<Trigger>, WorkError> {
        let workspace = self.workspace().cloned().unwrap_or_default();
        match UserClient::triggers(self).await {
            Ok(found) => found
                .into_iter()
                .map(|dto| dto.into_trigger(workspace.clone()).map_err(WorkError::from))
                .collect(),
            // An orchestrator from before triggers has no such route: it keeps none.
            Err(WorkError::NotFound { .. }) => Ok(Vec::new()),
            Err(other) => Err(other),
        }
    }

    async fn put_trigger(&self, trigger: &Trigger) -> Result<(), WorkError> {
        UserClient::put_trigger(self, &trigger.name, trigger)
            .await
            .map(|_| ())
    }
}
