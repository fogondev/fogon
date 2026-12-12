//! Fakes of the ports, for the tests of the sync use cases.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::state_store::{StateError, StateStore};
use crate::factory::domain::{
    AgentState, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo, NewRuntime, NewSyncRun,
    NewWorkflow, ProjectState, RegistryRepoState, RuntimeState, StateScope, SyncRun, WorkflowState,
};
use crate::shared::domain::Name;

#[derive(Default)]
struct Rows {
    next: u64,
    runtimes: Vec<(StateScope, RuntimeState)>,
    agents: Vec<(StateScope, AgentState)>,
    projects: Vec<(StateScope, ProjectState)>,
    workflows: Vec<(StateScope, WorkflowState)>,
    registry: Vec<(StateScope, RegistryRepoState)>,
    runs: Vec<SyncRun>,
}

impl Rows {
    fn id(&mut self) -> FogonId {
        self.next += 1;
        FogonId::parse(&format!("00000000-0000-7000-8000-{:012x}", self.next)).unwrap()
    }
}

/// An in-memory state store (only the scope and the lookups the sync tests need).
#[derive(Default)]
pub(crate) struct FakeState {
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
    async fn update_runtime(
        &self,
        scope: &StateScope,
        runtime: RuntimeState,
    ) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        replace(
            &mut rows.runtimes,
            scope,
            runtime,
            |r| &r.id,
            EntityKind::Runtime,
        )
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
            project: agent.project,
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
    async fn update_agent(&self, scope: &StateScope, agent: AgentState) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        replace(&mut rows.agents, scope, agent, |a| &a.id, EntityKind::Agent)
    }
    async fn remove_agent(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        drop_row(&mut rows.agents, scope, id, |a| &a.id, EntityKind::Agent)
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
    async fn update_project(
        &self,
        scope: &StateScope,
        project: ProjectState,
    ) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        replace(
            &mut rows.projects,
            scope,
            project,
            |p| &p.id,
            EntityKind::Project,
        )
    }
    async fn remove_project(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        rows.workflows
            .retain(|(s, w)| !(s == scope && &w.project == id));
        drop_row(
            &mut rows.projects,
            scope,
            id,
            |p| &p.id,
            EntityKind::Project,
        )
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
    async fn update_workflow(
        &self,
        scope: &StateScope,
        workflow: WorkflowState,
    ) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        replace(
            &mut rows.workflows,
            scope,
            workflow,
            |w| &w.id,
            EntityKind::Workflow,
        )
    }
    async fn remove_workflow(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        drop_row(
            &mut rows.workflows,
            scope,
            id,
            |w| &w.id,
            EntityKind::Workflow,
        )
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
    async fn remove_registry_repo(
        &self,
        scope: &StateScope,
        id: &FogonId,
    ) -> Result<(), StateError> {
        let mut rows = self.rows.lock().unwrap();
        drop_row(&mut rows.registry, scope, id, |r| &r.id, EntityKind::Repo)
    }
    async fn record_sync_run(&self, run: NewSyncRun) -> Result<SyncRun, StateError> {
        let mut rows = self.rows.lock().unwrap();
        let stored = SyncRun {
            id: rows.id(),
            scope: run.scope,
            started_at: run.started_at,
            finished_at: run.finished_at,
            outcome: run.outcome,
            changes: run.changes,
        };
        rows.runs.push(stored.clone());
        Ok(stored)
    }
    async fn sync_runs(&self, scope: &StateScope, limit: u32) -> Result<Vec<SyncRun>, StateError> {
        let rows = self.rows.lock().unwrap();
        let mut runs: Vec<SyncRun> = rows
            .runs
            .iter()
            .filter(|run| &run.scope == scope)
            .cloned()
            .collect();
        runs.reverse();
        runs.truncate(limit as usize);
        Ok(runs)
    }
}

fn not_found(kind: EntityKind, id: &FogonId) -> StateError {
    StateError::NotFound {
        kind,
        id: id.to_string(),
    }
}

fn replace<T>(
    rows: &mut [(StateScope, T)],
    scope: &StateScope,
    new: T,
    id: impl Fn(&T) -> &FogonId,
    kind: EntityKind,
) -> Result<(), StateError> {
    let wanted = id(&new).clone();
    let slot = rows
        .iter_mut()
        .find(|(s, row)| s == scope && id(row) == &wanted);
    slot.ok_or_else(|| not_found(kind, &wanted))?.1 = new;
    Ok(())
}

fn drop_row<T>(
    rows: &mut Vec<(StateScope, T)>,
    scope: &StateScope,
    wanted: &FogonId,
    id: impl Fn(&T) -> &FogonId,
    kind: EntityKind,
) -> Result<(), StateError> {
    let before = rows.len();
    rows.retain(|(s, row)| !(s == scope && id(row) == wanted));
    if rows.len() < before {
        Ok(())
    } else {
        Err(not_found(kind, wanted))
    }
}

/// An in-memory keychain with a log of its calls, optionally failing every one of them.
pub(crate) struct FakeCredentialStore {
    entries: Mutex<HashMap<String, crate::shared::domain::Secret>>,
    calls: Mutex<Vec<&'static str>>,
    failure: Option<super::token::CredentialError>,
}

impl FakeCredentialStore {
    pub(crate) fn empty() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
            failure: None,
        }
    }

    pub(crate) fn holding(account: &str, token: &str) -> Self {
        let store = Self::empty();
        store.entries.lock().unwrap().insert(
            account.to_owned(),
            crate::shared::domain::Secret::new(token),
        );
        store
    }

    pub(crate) fn failing(reason: super::token::CredentialError) -> Self {
        Self {
            failure: Some(reason),
            ..Self::empty()
        }
    }

    /// The operations asked of the store, in order.
    pub(crate) fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, call: &'static str) -> Result<(), super::token::CredentialError> {
        self.calls.lock().unwrap().push(call);
        self.failure.map_or(Ok(()), Err)
    }
}

impl super::token::CredentialStore for FakeCredentialStore {
    fn get(
        &self,
        key: &super::token::CredentialKey,
    ) -> Result<Option<crate::shared::domain::Secret>, super::token::CredentialError> {
        self.record("get")?;
        Ok(self.entries.lock().unwrap().get(key.account()).cloned())
    }

    fn set(
        &self,
        key: &super::token::CredentialKey,
        secret: &crate::shared::domain::Secret,
    ) -> Result<(), super::token::CredentialError> {
        self.record("set")?;
        self.entries
            .lock()
            .unwrap()
            .insert(key.account().to_owned(), secret.clone());
        Ok(())
    }

    fn delete(
        &self,
        key: &super::token::CredentialKey,
    ) -> Result<bool, super::token::CredentialError> {
        self.record("delete")?;
        Ok(self.entries.lock().unwrap().remove(key.account()).is_some())
    }

    fn name(&self) -> &'static str {
        "the fake keychain"
    }
}
