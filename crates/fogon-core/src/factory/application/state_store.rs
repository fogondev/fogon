use async_trait::async_trait;

use crate::factory::domain::{
    AgentState, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo, NewRuntime, NewSyncRun,
    NewWorkflow, ProjectState, RegistryRepoState, RuntimeState, StateScope, SyncRun, WorkflowState,
};
use crate::shared::domain::Name;

/// Port to the state: what Fogón created in the orchestrator, so `sync` can compare it with
/// `factory.yaml` (D6, D8). Names are unique per scope; every method only sees its scope.
#[async_trait]
pub trait StateStore: Send + Sync {
    /// Stores a runtime and gives it a new ID.
    ///
    /// # Errors
    /// `AlreadyExists` when the name is taken in the scope.
    async fn insert_runtime(
        &self,
        scope: &StateScope,
        runtime: NewRuntime,
    ) -> Result<RuntimeState, StateError>;
    /// The runtime with that name, if any.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn runtime(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<RuntimeState>, StateError>;
    /// Every runtime of the scope, ordered by name.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn runtimes(&self, scope: &StateScope) -> Result<Vec<RuntimeState>, StateError>;
    /// Replaces every field but the ID.
    ///
    /// # Errors
    /// `NotFound` when the ID is not in the scope; `AlreadyExists` on a rename to a taken name.
    async fn update_runtime(
        &self,
        scope: &StateScope,
        runtime: RuntimeState,
    ) -> Result<(), StateError>;
    /// Removes a runtime.
    ///
    /// # Errors
    /// `NotFound` when absent; `InUse` when an agent references it.
    async fn remove_runtime(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError>;

    /// Stores an agent and gives it a new ID.
    ///
    /// # Errors
    /// `AlreadyExists` on a taken name; `NotFound` (kind runtime) when its runtime is not in the scope.
    async fn insert_agent(
        &self,
        scope: &StateScope,
        agent: NewAgent,
    ) -> Result<AgentState, StateError>;
    /// The agent with that name, if any.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn agent(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<AgentState>, StateError>;
    /// Every agent of the scope, ordered by name.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn agents(&self, scope: &StateScope) -> Result<Vec<AgentState>, StateError>;
    /// Replaces every field but the ID.
    ///
    /// # Errors
    /// `NotFound` (the agent or its runtime); `AlreadyExists` on a rename to a taken name.
    async fn update_agent(&self, scope: &StateScope, agent: AgentState) -> Result<(), StateError>;
    /// Removes an agent.
    ///
    /// # Errors
    /// `NotFound` when absent; `InUse` when a project team contains it.
    async fn remove_agent(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError>;

    /// Stores a project and gives it a new ID.
    ///
    /// # Errors
    /// `AlreadyExists` on a taken name; `NotFound` (kind agent) for a team member that is not an
    /// agent of the scope; `Invalid` for duplicate team members.
    async fn insert_project(
        &self,
        scope: &StateScope,
        project: NewProject,
    ) -> Result<ProjectState, StateError>;
    /// The project with that name, if any.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn project(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<ProjectState>, StateError>;
    /// Every project of the scope, ordered by name.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn projects(&self, scope: &StateScope) -> Result<Vec<ProjectState>, StateError>;
    /// Replaces every field but the ID.
    ///
    /// # Errors
    /// Same as [`StateStore::insert_project`], plus `NotFound` for the project.
    async fn update_project(
        &self,
        scope: &StateScope,
        project: ProjectState,
    ) -> Result<(), StateError>;
    /// Removes a project, its team rows and its workflow row.
    ///
    /// # Errors
    /// `NotFound` when absent.
    async fn remove_project(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError>;

    /// Stores the workflow of a project and gives it a new ID.
    ///
    /// # Errors
    /// `NotFound` (kind project) when the project is not in the scope; `AlreadyExists` when the
    /// project already has a workflow.
    async fn insert_workflow(
        &self,
        scope: &StateScope,
        workflow: NewWorkflow,
    ) -> Result<WorkflowState, StateError>;
    /// The workflow of a project, if any.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn workflow(
        &self,
        scope: &StateScope,
        project: &FogonId,
    ) -> Result<Option<WorkflowState>, StateError>;
    /// Every workflow of the scope, ordered by project ID.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn workflows(&self, scope: &StateScope) -> Result<Vec<WorkflowState>, StateError>;
    /// Replaces the remote ID of a workflow.
    ///
    /// # Errors
    /// `NotFound` when the ID is not in the scope.
    async fn update_workflow(
        &self,
        scope: &StateScope,
        workflow: WorkflowState,
    ) -> Result<(), StateError>;
    /// Removes a workflow.
    ///
    /// # Errors
    /// `NotFound` when absent.
    async fn remove_workflow(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError>;

    /// Stores a registry repository sync added and gives it a new ID.
    ///
    /// # Errors
    /// `AlreadyExists` when the URL is already stored in the scope.
    async fn insert_registry_repo(
        &self,
        scope: &StateScope,
        repo: NewRegistryRepo,
    ) -> Result<RegistryRepoState, StateError>;
    /// Every registry repository sync added in the scope, ordered by URL.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn registry_repos(
        &self,
        scope: &StateScope,
    ) -> Result<Vec<RegistryRepoState>, StateError>;
    /// Removes a registry repository.
    ///
    /// # Errors
    /// `NotFound` when absent.
    async fn remove_registry_repo(
        &self,
        scope: &StateScope,
        id: &FogonId,
    ) -> Result<(), StateError>;

    /// Records a sync run and all its changes in one transaction.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn record_sync_run(&self, run: NewSyncRun) -> Result<SyncRun, StateError>;
    /// The most recent runs of the scope (by start time, ties by ID), at most `limit`, each with
    /// its changes in order.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn sync_runs(&self, scope: &StateScope, limit: u32) -> Result<Vec<SyncRun>, StateError>;
}

/// Failure of the state store. Messages never include row contents beyond names and IDs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StateError {
    /// An ID that is not in the scope.
    #[error("{kind} {id} not found")]
    NotFound {
        /// Kind of entity.
        kind: EntityKind,
        /// The ID, quoted.
        id: String,
    },
    /// A name already taken in the scope.
    #[error("{kind} {name} already exists")]
    AlreadyExists {
        /// Kind of entity.
        kind: EntityKind,
        /// The name, quoted.
        name: String,
    },
    /// Something still references it.
    #[error("{kind} {name} is still in use")]
    InUse {
        /// Kind of entity.
        kind: EntityKind,
        /// The name or ID, quoted.
        name: String,
    },
    /// A value the port rejects before storing it.
    #[error("invalid state value: {0}")]
    Invalid(String),
    /// The file was written by a newer Fogón.
    #[error(
        "state database schema version {found} is newer than this Fogón supports ({supported}); upgrade Fogón"
    )]
    NewerSchema {
        /// Highest version in the file.
        found: i64,
        /// Highest version this build knows.
        supported: i64,
    },
    /// The applied migrations do not match this build.
    #[error("state database migration {version} does not match this Fogón")]
    SchemaMismatch {
        /// The offending version.
        version: i64,
    },
    /// A stored row cannot be read back into the domain.
    #[error("state database has an invalid row: {0}")]
    Corrupt(String),
    /// The database cannot be opened, created, locked in time or is not a SQLite file.
    #[error("state database unavailable: {0}")]
    Unavailable(String),
}
