//! Fakes of the ports, for the tests of the sync use cases.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::pack::{BrigadePack, PackError, RoleDoc, TemplateStep, WorkflowTemplate};
use super::ports::OrchestratorError;
use super::state_store::{StateError, StateStore};
use super::sync_port::{
    AgentSpec, LiveResource, LiveWorkspace, NewStatus, OrchestratorSync, ProjectSpec,
    RegistryWrite, WorkflowSpec,
};
use crate::factory::domain::{
    AgentState, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo, NewRuntime, NewSyncRun,
    NewWorkflow, ProjectState, RegistryRepoState, RemoteId, Role, RuntimeState, StateScope,
    SyncRun, WorkflowState,
};
use crate::shared::domain::Name;

/// A pack with a small workflow that has a handler for each of the five roles.
pub(super) struct FakePack;

impl BrigadePack for FakePack {
    fn role(&self, role: Role) -> Result<RoleDoc, PackError> {
        Ok(RoleDoc {
            description: format!("The {} role", role.id()),
            instructions: format!(
                "---\nid: {}\n---\n# Instructions for {}\n",
                role.id(),
                role.id()
            ),
        })
    }

    fn workflow_template(&self) -> Result<WorkflowTemplate, PackError> {
        let step = |key: &str, handler: Option<Role>, next: Option<&str>| TemplateStep {
            status_key: key.to_owned(),
            handler,
            instructions: handler
                .map_or_else(String::new, |role| format!("Do the {} part.", role.id())),
            next_status_key: next.map(str::to_owned),
            back_status_key: None,
        };
        Ok(WorkflowTemplate {
            name: "Fogón brigade".to_owned(),
            description: "template".to_owned(),
            preamble: "Project {project} at {project_repo}, memory {memory_repo}, language {human_language}.".to_owned(),
            steps: vec![
                step("backlog", None, None),
                step("todo", Some(Role::ChiefOfStaff), Some("spec_ready")),
                step("spec_ready", Some(Role::Architect), Some("in_dev")),
                step("in_dev", Some(Role::Developer), Some("integration")),
                step("integration", Some(Role::DevOps), Some("security_review")),
                step("security_review", Some(Role::Ciso), Some("done")),
                step("done", None, None),
            ],
        })
    }
}

/// An orchestrator that serves a fixed workspace and records every write it is asked for.
#[derive(Default)]
pub(super) struct FakeOrchestrator {
    pub(super) workspace: Mutex<LiveWorkspace>,
    pub(super) resources: Mutex<HashMap<String, Vec<LiveResource>>>,
    pub(super) writes: Mutex<Vec<String>>,
}

impl FakeOrchestrator {
    fn write(&self, what: String) -> Result<(), OrchestratorError> {
        self.writes.lock().unwrap().push(what);
        Err(OrchestratorError::Unreachable(
            "writes are not simulated".into(),
        ))
    }
}

#[async_trait]
impl OrchestratorSync for FakeOrchestrator {
    async fn snapshot(&self) -> Result<LiveWorkspace, OrchestratorError> {
        Ok(self.workspace.lock().unwrap().clone())
    }
    async fn project_repos(
        &self,
        project: &RemoteId,
    ) -> Result<Vec<LiveResource>, OrchestratorError> {
        Ok(self
            .resources
            .lock()
            .unwrap()
            .get(project.as_str())
            .cloned()
            .unwrap_or_default())
    }
    async fn create_status(&self, status: &NewStatus) -> Result<(), OrchestratorError> {
        self.write(format!("create_status {}", status.key))
    }
    async fn set_registry(&self, _: &[RegistryWrite]) -> Result<(), OrchestratorError> {
        self.write("set_registry".into())
    }
    async fn create_agent(&self, agent: &AgentSpec) -> Result<RemoteId, OrchestratorError> {
        self.write(format!("create_agent {}", agent.name))
            .map(|()| unreachable_id())
    }
    async fn update_agent(&self, id: &RemoteId, _: &AgentSpec) -> Result<(), OrchestratorError> {
        self.write(format!("update_agent {id}"))
    }
    async fn archive_agent(&self, id: &RemoteId) -> Result<(), OrchestratorError> {
        self.write(format!("archive_agent {id}"))
    }
    async fn create_workflow(
        &self,
        workflow: &WorkflowSpec,
    ) -> Result<RemoteId, OrchestratorError> {
        self.write(format!("create_workflow {}", workflow.name))
            .map(|()| unreachable_id())
    }
    async fn update_workflow(
        &self,
        id: &RemoteId,
        _: &WorkflowSpec,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("update_workflow {id}"))
    }
    async fn create_project(&self, project: &ProjectSpec) -> Result<RemoteId, OrchestratorError> {
        self.write(format!("create_project {}", project.title))
            .map(|()| unreachable_id())
    }
    async fn update_project_title(&self, id: &RemoteId, _: &str) -> Result<(), OrchestratorError> {
        self.write(format!("update_project_title {id}"))
    }
    async fn set_project_workflow(
        &self,
        id: &RemoteId,
        _: &RemoteId,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("set_project_workflow {id}"))
    }
    async fn add_project_repo(&self, id: &RemoteId, _: &str) -> Result<(), OrchestratorError> {
        self.write(format!("add_project_repo {id}"))
    }
    async fn remove_project_resource(
        &self,
        id: &RemoteId,
        _: &RemoteId,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("remove_project_resource {id}"))
    }
    async fn archive_project(&self, id: &RemoteId) -> Result<(), OrchestratorError> {
        self.write(format!("archive_project {id}"))
    }
}

fn unreachable_id() -> RemoteId {
    RemoteId::new("never").unwrap()
}

#[derive(Default)]
struct Rows {
    next: u64,
    runtimes: Vec<(StateScope, RuntimeState)>,
    agents: Vec<(StateScope, AgentState)>,
    projects: Vec<(StateScope, ProjectState)>,
    workflows: Vec<(StateScope, WorkflowState)>,
    registry: Vec<(StateScope, RegistryRepoState)>,
}

impl Rows {
    fn id(&mut self) -> FogonId {
        self.next += 1;
        FogonId::parse(&format!("00000000-0000-7000-8000-{:012x}", self.next)).unwrap()
    }
}

/// An in-memory state store (only the scope and the lookups the sync tests need).
#[derive(Default)]
pub(super) struct FakeState {
    rows: Mutex<Rows>,
}

fn unsupported() -> StateError {
    StateError::Unavailable("not supported by the fake".into())
}

#[async_trait]
impl StateStore for FakeState {
    async fn insert_runtime(
        &self,
        scope: &StateScope,
        runtime: NewRuntime,
    ) -> Result<RuntimeState, StateError> {
        let mut rows = self.rows.lock().unwrap();
        let state = RuntimeState {
            id: rows.id(),
            name: runtime.name,
            kind: runtime.kind,
            remote_id: runtime.remote_id,
        };
        rows.runtimes.push((scope.clone(), state.clone()));
        Ok(state)
    }
    async fn runtime(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<RuntimeState>, StateError> {
        Ok(self
            .runtimes(scope)
            .await?
            .into_iter()
            .find(|r| &r.name == name))
    }
    async fn runtimes(&self, scope: &StateScope) -> Result<Vec<RuntimeState>, StateError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .runtimes
            .iter()
            .filter(|(s, _)| s == scope)
            .map(|(_, r)| r.clone())
            .collect())
    }
    async fn update_runtime(&self, _: &StateScope, _: RuntimeState) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn remove_runtime(&self, _: &StateScope, _: &FogonId) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn insert_agent(
        &self,
        scope: &StateScope,
        agent: NewAgent,
    ) -> Result<AgentState, StateError> {
        let mut rows = self.rows.lock().unwrap();
        let state = AgentState {
            id: rows.id(),
            name: agent.name,
            role: agent.role,
            provider: agent.provider,
            runtime: agent.runtime,
            remote_id: agent.remote_id,
        };
        rows.agents.push((scope.clone(), state.clone()));
        Ok(state)
    }
    async fn agent(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<AgentState>, StateError> {
        Ok(self
            .agents(scope)
            .await?
            .into_iter()
            .find(|a| &a.name == name))
    }
    async fn agents(&self, scope: &StateScope) -> Result<Vec<AgentState>, StateError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .agents
            .iter()
            .filter(|(s, _)| s == scope)
            .map(|(_, a)| a.clone())
            .collect())
    }
    async fn update_agent(&self, _: &StateScope, _: AgentState) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn remove_agent(&self, _: &StateScope, _: &FogonId) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn insert_project(
        &self,
        scope: &StateScope,
        project: NewProject,
    ) -> Result<ProjectState, StateError> {
        let mut rows = self.rows.lock().unwrap();
        let state = ProjectState {
            id: rows.id(),
            name: project.name,
            home_repo: project.home_repo,
            team: project.team,
            remote_id: project.remote_id,
        };
        rows.projects.push((scope.clone(), state.clone()));
        Ok(state)
    }
    async fn project(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<ProjectState>, StateError> {
        Ok(self
            .projects(scope)
            .await?
            .into_iter()
            .find(|p| &p.name == name))
    }
    async fn projects(&self, scope: &StateScope) -> Result<Vec<ProjectState>, StateError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .projects
            .iter()
            .filter(|(s, _)| s == scope)
            .map(|(_, p)| p.clone())
            .collect())
    }
    async fn update_project(&self, _: &StateScope, _: ProjectState) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn remove_project(&self, _: &StateScope, _: &FogonId) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn insert_workflow(
        &self,
        scope: &StateScope,
        workflow: NewWorkflow,
    ) -> Result<WorkflowState, StateError> {
        let mut rows = self.rows.lock().unwrap();
        let state = WorkflowState {
            id: rows.id(),
            project: workflow.project,
            remote_id: workflow.remote_id,
        };
        rows.workflows.push((scope.clone(), state.clone()));
        Ok(state)
    }
    async fn workflow(
        &self,
        scope: &StateScope,
        project: &FogonId,
    ) -> Result<Option<WorkflowState>, StateError> {
        Ok(self
            .workflows(scope)
            .await?
            .into_iter()
            .find(|w| &w.project == project))
    }
    async fn workflows(&self, scope: &StateScope) -> Result<Vec<WorkflowState>, StateError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .workflows
            .iter()
            .filter(|(s, _)| s == scope)
            .map(|(_, w)| w.clone())
            .collect())
    }
    async fn update_workflow(&self, _: &StateScope, _: WorkflowState) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn remove_workflow(&self, _: &StateScope, id: &FogonId) -> Result<(), StateError> {
        Err(StateError::NotFound {
            kind: EntityKind::Workflow,
            id: id.to_string(),
        })
    }
    async fn insert_registry_repo(
        &self,
        scope: &StateScope,
        repo: NewRegistryRepo,
    ) -> Result<RegistryRepoState, StateError> {
        let mut rows = self.rows.lock().unwrap();
        let state = RegistryRepoState {
            id: rows.id(),
            url: repo.url,
            added_at: repo.added_at,
        };
        rows.registry.push((scope.clone(), state.clone()));
        Ok(state)
    }
    async fn registry_repos(
        &self,
        scope: &StateScope,
    ) -> Result<Vec<RegistryRepoState>, StateError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .registry
            .iter()
            .filter(|(s, _)| s == scope)
            .map(|(_, r)| r.clone())
            .collect())
    }
    async fn remove_registry_repo(&self, _: &StateScope, _: &FogonId) -> Result<(), StateError> {
        Err(unsupported())
    }
    async fn record_sync_run(&self, _: NewSyncRun) -> Result<SyncRun, StateError> {
        Err(unsupported())
    }
    async fn sync_runs(&self, _: &StateScope, _: u32) -> Result<Vec<SyncRun>, StateError> {
        Ok(Vec::new())
    }
}
