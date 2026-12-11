use async_trait::async_trait;

use super::ports::OrchestratorError;
use crate::factory::domain::{RemoteId, Timestamp};

/// Port to the clock. The CLI passes the system clock, tests a fixed one.
pub trait Clock: Send + Sync {
    /// The current time.
    fn now(&self) -> Timestamp;
}

/// A repository of the workspace registry, as the orchestrator holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// The URL.
    pub url: String,
    /// The entry exactly as received (opaque to the core). Writing the registry sends it back
    /// unchanged, so fields Fogón does not know are never lost.
    pub raw: String,
}

/// One element of a registry write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryWrite {
    /// An entry that stays, sent back as received.
    Keep(RegistryEntry),
    /// A URL to add.
    Add(String),
}

/// A runtime of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRuntime {
    /// ID of the runtime.
    pub id: RemoteId,
    /// ID of the daemon that registered it.
    pub daemon_id: String,
    /// The name the daemon proposed (`Claude (fogon-mac-mini)`); used for matching.
    pub name: String,
    /// The name shown to humans (a custom name when set, else `name`); never used for matching.
    pub display_name: String,
    /// The provider id of the orchestrator (`claude`, `codex`, `gemini`).
    pub provider: String,
    /// Whether it runs on a local daemon.
    pub local: bool,
    /// Whether the daemon is connected.
    pub online: bool,
}

/// An agent of the workspace (not archived).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveAgent {
    /// ID.
    pub id: RemoteId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Instructions.
    pub instructions: String,
    /// The runtime it runs on.
    pub runtime_id: RemoteId,
    /// The model it runs on; none when Multica reports an empty one (the runtime's default).
    pub model: Option<String>,
}

/// One step of a workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowStep {
    /// Status key.
    pub status_key: String,
    /// ID of the agent that handles the step, when one does.
    pub handler: Option<RemoteId>,
    /// Instructions (empty without a handler).
    pub instructions: String,
    /// Next status key.
    pub next_status_key: Option<String>,
    /// Back status key.
    pub back_status_key: Option<String>,
}

/// A workflow of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveWorkflow {
    /// ID.
    pub id: RemoteId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Whether it is the default workflow of the workspace.
    pub is_default: bool,
    /// Projects bound to it.
    pub project_ids: Vec<RemoteId>,
    /// Steps, in order.
    pub steps: Vec<WorkflowStep>,
}

/// A project of the workspace (not archived).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveProject {
    /// ID.
    pub id: RemoteId,
    /// Title.
    pub title: String,
    /// The workflow it is bound to, if any.
    pub workflow_id: Option<RemoteId>,
}

/// A `github_repo` resource of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveResource {
    /// ID of the resource.
    pub id: RemoteId,
    /// The repository URL.
    pub url: String,
}

/// Everything sync reads from a workspace in one go (archived entities left out).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveWorkspace {
    /// ID of the workspace.
    pub workspace_id: String,
    /// Keys of the status catalog.
    pub statuses: Vec<String>,
    /// The repository registry.
    pub registry: Vec<RegistryEntry>,
    /// Runtimes.
    pub runtimes: Vec<LiveRuntime>,
    /// Agents.
    pub agents: Vec<LiveAgent>,
    /// Workflows.
    pub workflows: Vec<LiveWorkflow>,
    /// Projects.
    pub projects: Vec<LiveProject>,
    /// Issues sitting in a status the old workflow had and Multica's fixed statuses do not (`qa`, D77), as
    /// `(issue key, status key)`: they finish under the old flow before sync changes it.
    pub retired_status_issues: Vec<(String, String)>,
}

/// The statuses of the workflow before D77 that the template no longer has. An issue left in one
/// of them would be stranded by the migration.
pub const RETIRED_STATUSES: [&str; 1] = ["qa"];

/// A status to create in the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStatus {
    /// Key.
    pub key: String,
    /// Display name.
    pub name: String,
    /// Category.
    pub category: String,
    /// Color, `#rrggbb`.
    pub color: String,
}

/// The fields of an agent that sync owns. Nothing else is ever sent on update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSpec {
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Instructions.
    pub instructions: String,
    /// Runtime.
    pub runtime_id: RemoteId,
    /// Model, when the role sets one. None is never sent: a model set by hand stays.
    pub model: Option<String>,
}

/// A workflow to create or to replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowSpec {
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Steps, in order.
    pub steps: Vec<WorkflowStep>,
}

/// A project to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSpec {
    /// Title.
    pub title: String,
    /// The workflow it is bound to.
    pub workflow_id: RemoteId,
    /// URLs of its `github_repo` resources.
    pub repos: Vec<String>,
}

/// Port to the orchestrator for `fogon sync`: read the whole workspace, write the entities sync
/// owns. Separate from [`Orchestrator`](super::Orchestrator) so `doctor` is unaffected.
///
/// Every write names an ID that came from the latest [`snapshot`](Self::snapshot) or from a
/// create of the same run. Creates return the new ID.
#[async_trait]
pub trait OrchestratorSync: Send + Sync {
    /// Reads the workspace.
    async fn snapshot(&self) -> Result<LiveWorkspace, OrchestratorError>;
    /// The `github_repo` resources of a project.
    async fn project_repos(
        &self,
        project: &RemoteId,
    ) -> Result<Vec<LiveResource>, OrchestratorError>;
    /// Adds a status to the catalog.
    async fn create_status(&self, status: &NewStatus) -> Result<(), OrchestratorError>;
    /// Replaces the registry with exactly these entries, in this order.
    async fn set_registry(&self, entries: &[RegistryWrite]) -> Result<(), OrchestratorError>;
    /// Creates an agent.
    async fn create_agent(&self, agent: &AgentSpec) -> Result<RemoteId, OrchestratorError>;
    /// Updates the fields sync owns.
    async fn update_agent(&self, id: &RemoteId, agent: &AgentSpec)
    -> Result<(), OrchestratorError>;
    /// Archives an agent.
    async fn archive_agent(&self, id: &RemoteId) -> Result<(), OrchestratorError>;
    /// Creates a workflow.
    async fn create_workflow(&self, workflow: &WorkflowSpec)
    -> Result<RemoteId, OrchestratorError>;
    /// Replaces a workflow's name, description and steps.
    async fn update_workflow(
        &self,
        id: &RemoteId,
        workflow: &WorkflowSpec,
    ) -> Result<(), OrchestratorError>;
    /// Creates a project with its workflow and `github_repo` resources.
    async fn create_project(&self, project: &ProjectSpec) -> Result<RemoteId, OrchestratorError>;
    /// Changes a project's title.
    async fn update_project_title(
        &self,
        id: &RemoteId,
        title: &str,
    ) -> Result<(), OrchestratorError>;
    /// Binds a project to a workflow.
    async fn set_project_workflow(
        &self,
        id: &RemoteId,
        workflow: &RemoteId,
    ) -> Result<(), OrchestratorError>;
    /// Attaches a `github_repo` resource to a project.
    async fn add_project_repo(&self, id: &RemoteId, url: &str) -> Result<(), OrchestratorError>;
    /// Detaches a resource from a project.
    async fn remove_project_resource(
        &self,
        project: &RemoteId,
        resource: &RemoteId,
    ) -> Result<(), OrchestratorError>;
    /// Archives a project.
    async fn archive_project(&self, id: &RemoteId) -> Result<(), OrchestratorError>;
}
