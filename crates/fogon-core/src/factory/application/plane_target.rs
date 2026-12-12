//! The control plane, in this process, as the target of `fogon apply` and `fogon sync` (D139):
//! one workspace of it. The remote client is the other [`DeclarativeTarget`]; the code that plans
//! and applies is the same for both.

use async_trait::async_trait;

use super::apply::DeclarativeTarget;
use crate::work::application::{AgentOverrides, ControlPlane, TicketFilter, WorkError};
use crate::work::domain::{Agent, AgentName, Project, WorkspaceName};

/// A workspace of a control plane that lives in this process.
#[derive(Clone)]
pub struct PlaneTarget {
    plane: ControlPlane,
    workspace: WorkspaceName,
}

impl PlaneTarget {
    /// The target over `workspace` of `plane`.
    #[must_use]
    pub fn new(plane: ControlPlane, workspace: WorkspaceName) -> Self {
        Self { plane, workspace }
    }
}

#[async_trait]
impl DeclarativeTarget for PlaneTarget {
    async fn agents(&self) -> Result<Vec<Agent>, WorkError> {
        self.plane.agents(&self.workspace).await
    }

    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        self.plane.projects_in(&self.workspace).await
    }

    async fn assigned(&self, project: &str) -> Result<Vec<AgentName>, WorkError> {
        self.plane.agents_of_project(&self.workspace, project).await
    }

    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError> {
        let filter = TicketFilter {
            project: Some(project.to_owned()),
            status: None,
        };
        Ok(!self.plane.tickets(&filter, 1).await?.is_empty())
    }

    async fn create_agent(
        &self,
        name: &AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError> {
        self.plane
            .create_agent(&self.workspace, name.clone(), template, overrides)
            .await
    }

    async fn edit_agent(&self, agent: &Agent) -> Result<(), WorkError> {
        self.plane.put_agent(agent.clone()).await.map(|_| ())
    }

    async fn apply_project(&self, project: Project) -> Result<(), WorkError> {
        self.plane.apply_project(project).await
    }

    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        self.plane
            .assign_agent(&self.workspace, project, agent)
            .await
    }

    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        self.plane
            .unassign_agent(&self.workspace, project, agent)
            .await
    }

    async fn set_default_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        self.plane
            .set_default_agent(&self.workspace, project, agent)
            .await
            .map(|_| ())
    }
}
