//! Fakes of the ports, for the tests of the sync use cases.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::pack::{BrigadePack, PackError, RoleDoc, TemplateStep, WorkflowTemplate};
use super::ports::OrchestratorError;
use super::state_store::{StateError, StateStore};
use super::sync_port::{
    AgentSpec, LiveAgent, LiveProject, LiveResource, LiveWorkflow, LiveWorkspace, NewStatus,
    OrchestratorSync, ProjectSpec, RegistryEntry, RegistryWrite, WorkflowSpec,
};
use crate::factory::domain::{
    AgentState, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo, NewRuntime, NewSyncRun,
    NewWorkflow, ProjectState, RegistryRepoState, RemoteId, Role, RolePermissions, RuntimeState,
    StateScope, SyncRun, WorkflowState,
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
            permissions: RolePermissions::default(),
            // Only the architect sets a model: the others show what a role without one does.
            model: (role == Role::Architect).then(|| "opus".to_owned()),
        })
    }

    fn workflow_template(&self) -> Result<WorkflowTemplate, PackError> {
        let step = |key: &str, handler: Option<Role>, next: Option<&str>| TemplateStep {
            status_name: None,
            status_key: key.to_owned(),
            handler,
            instructions: handler
                .map_or_else(String::new, |role| format!("Do the {} part.", role.id())),
            next_status_key: next.map(str::to_owned),
            back_status_key: None,
            back_by_kind: std::collections::BTreeMap::new(),
            when_gate: None,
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

/// A simulated orchestrator: serves a workspace, applies every write to it and records it.
/// `fail_write` makes the n-th write (1-based) fail.
#[derive(Default)]
pub(super) struct FakeOrchestrator {
    pub(super) workspace: Mutex<LiveWorkspace>,
    pub(super) resources: Mutex<HashMap<String, Vec<LiveResource>>>,
    pub(super) writes: Mutex<Vec<String>>,
    pub(super) fail_write: Mutex<Option<usize>>,
    /// IDs that are in the snapshot but answer 404 to every write that names them.
    pub(super) gone: Mutex<Vec<String>>,
    next_id: Mutex<u64>,
}

impl FakeOrchestrator {
    /// Records the write; fails when it is the one that must fail.
    fn write(&self, what: String) -> Result<(), OrchestratorError> {
        let mut writes = self.writes.lock().unwrap();
        let gone = self.gone.lock().unwrap().iter().any(|id| what.contains(id));
        writes.push(what);
        if gone {
            return Err(OrchestratorError::NotFound);
        }
        if *self.fail_write.lock().unwrap() == Some(writes.len()) {
            return Err(OrchestratorError::Unreachable("injected failure".into()));
        }
        Ok(())
    }

    fn new_id(&self, prefix: &str) -> RemoteId {
        let mut next = self.next_id.lock().unwrap();
        *next += 1;
        RemoteId::new(format!("{prefix}-{next}")).unwrap()
    }

    fn with<R>(&self, f: impl FnOnce(&mut LiveWorkspace) -> R) -> R {
        f(&mut self.workspace.lock().unwrap())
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
        self.write(format!("create_status {}", status.key))?;
        self.with(|w| w.statuses.push(status.key.clone()));
        Ok(())
    }
    async fn set_registry(&self, entries: &[RegistryWrite]) -> Result<(), OrchestratorError> {
        self.write("set_registry".into())?;
        let registry = entries
            .iter()
            .map(|entry| match entry {
                RegistryWrite::Keep(kept) => kept.clone(),
                RegistryWrite::Add(url) => RegistryEntry {
                    url: url.clone(),
                    raw: format!("{{\"url\":\"{url}\"}}"),
                },
            })
            .collect();
        self.with(|w| w.registry = registry);
        Ok(())
    }
    async fn create_agent(&self, agent: &AgentSpec) -> Result<RemoteId, OrchestratorError> {
        self.write(format!("create_agent {}", agent.name))?;
        let id = self.new_id("agent");
        self.with(|w| {
            w.agents.push(LiveAgent {
                id: id.clone(),
                name: agent.name.clone(),
                description: agent.description.clone(),
                instructions: agent.instructions.clone(),
                runtime_id: agent.runtime_id.clone(),
                model: agent.model.clone(),
            });
        });
        Ok(id)
    }
    async fn update_agent(
        &self,
        id: &RemoteId,
        agent: &AgentSpec,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("update_agent {id}"))?;
        self.with(|w| {
            let live = w.agents.iter_mut().find(|a| &a.id == id);
            let live = live.ok_or(OrchestratorError::NotFound)?;
            live.name = agent.name.clone();
            live.description = agent.description.clone();
            live.instructions = agent.instructions.clone();
            live.runtime_id = agent.runtime_id.clone();
            // A spec without a model leaves the agent's own, as the adapter does.
            if agent.model.is_some() {
                live.model.clone_from(&agent.model);
            }
            Ok(())
        })
    }
    async fn archive_agent(&self, id: &RemoteId) -> Result<(), OrchestratorError> {
        self.write(format!("archive_agent {id}"))?;
        self.with(|w| {
            let before = w.agents.len();
            w.agents.retain(|a| &a.id != id);
            (w.agents.len() < before)
                .then_some(())
                .ok_or(OrchestratorError::NotFound)
        })
    }
    async fn create_workflow(
        &self,
        workflow: &WorkflowSpec,
    ) -> Result<RemoteId, OrchestratorError> {
        self.write(format!("create_workflow {}", workflow.name))?;
        let id = self.new_id("workflow");
        self.with(|w| {
            w.workflows.push(LiveWorkflow {
                id: id.clone(),
                name: workflow.name.clone(),
                description: workflow.description.clone(),
                is_default: false,
                project_ids: Vec::new(),
                steps: workflow.steps.clone(),
            });
        });
        Ok(id)
    }
    async fn update_workflow(
        &self,
        id: &RemoteId,
        workflow: &WorkflowSpec,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("update_workflow {id}"))?;
        self.with(|w| {
            let live = w.workflows.iter_mut().find(|x| &x.id == id);
            let live = live.ok_or(OrchestratorError::NotFound)?;
            live.name = workflow.name.clone();
            live.description = workflow.description.clone();
            live.steps = workflow.steps.clone();
            Ok(())
        })
    }
    async fn create_project(&self, project: &ProjectSpec) -> Result<RemoteId, OrchestratorError> {
        self.write(format!("create_project {}", project.title))?;
        let id = self.new_id("project");
        self.with(|w| {
            w.projects.push(LiveProject {
                id: id.clone(),
                title: project.title.clone(),
                workflow_id: Some(project.workflow_id.clone()),
            });
            if let Some(flow) = w.workflows.iter_mut().find(|f| f.id == project.workflow_id) {
                flow.project_ids.push(id.clone());
            }
        });
        let resources = project
            .repos
            .iter()
            .map(|url| LiveResource {
                id: self.new_id("resource"),
                url: url.clone(),
            })
            .collect();
        self.resources
            .lock()
            .unwrap()
            .insert(id.to_string(), resources);
        Ok(id)
    }
    async fn update_project_title(
        &self,
        id: &RemoteId,
        title: &str,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("update_project_title {id}"))?;
        self.with(|w| {
            let live = w.projects.iter_mut().find(|p| &p.id == id);
            live.ok_or(OrchestratorError::NotFound)?.title = title.to_owned();
            Ok(())
        })
    }
    async fn set_project_workflow(
        &self,
        id: &RemoteId,
        workflow: &RemoteId,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("set_project_workflow {id}"))?;
        self.with(|w| {
            let live = w.projects.iter_mut().find(|p| &p.id == id);
            live.ok_or(OrchestratorError::NotFound)?.workflow_id = Some(workflow.clone());
            for flow in &mut w.workflows {
                flow.project_ids.retain(|p| p != id);
                if &flow.id == workflow {
                    flow.project_ids.push(id.clone());
                }
            }
            Ok(())
        })
    }
    async fn add_project_repo(&self, id: &RemoteId, url: &str) -> Result<(), OrchestratorError> {
        self.write(format!("add_project_repo {id}"))?;
        let resource = LiveResource {
            id: self.new_id("resource"),
            url: url.to_owned(),
        };
        let mut resources = self.resources.lock().unwrap();
        resources.entry(id.to_string()).or_default().push(resource);
        Ok(())
    }
    async fn remove_project_resource(
        &self,
        project: &RemoteId,
        resource: &RemoteId,
    ) -> Result<(), OrchestratorError> {
        self.write(format!("remove_project_resource {project}"))?;
        let mut resources = self.resources.lock().unwrap();
        let list = resources.entry(project.to_string()).or_default();
        let before = list.len();
        list.retain(|r| &r.id != resource);
        (list.len() < before)
            .then_some(())
            .ok_or(OrchestratorError::NotFound)
    }
    async fn archive_project(&self, id: &RemoteId) -> Result<(), OrchestratorError> {
        self.write(format!("archive_project {id}"))?;
        self.with(|w| {
            let before = w.projects.len();
            w.projects.retain(|p| &p.id != id);
            (w.projects.len() < before)
                .then_some(())
                .ok_or(OrchestratorError::NotFound)
        })
    }
}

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
            role: agent.role,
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
        let in_use = rows
            .projects
            .iter()
            .any(|(s, p)| s == scope && p.team.contains(id));
        if in_use {
            return Err(StateError::InUse {
                kind: EntityKind::Agent,
                name: id.to_string(),
            });
        }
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
