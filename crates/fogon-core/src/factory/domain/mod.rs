//! The configuration of a factory: unvalidated drafts and the validated model.

mod draft;
mod model;
mod permissions;
mod state;

pub use draft::{
    AgentDraft, FactoryDraft, HumanDraft, OrchestratorDraft, ProjectDraft, RepoDraft, RuntimeDraft,
};
pub use model::{
    Agent, Factory, Human, LanguageTag, Level, Orchestrator, OrchestratorKind, Project, Provider,
    Repo, Role, Runtime, RuntimeKind,
};
pub use permissions::{RolePermissions, StackCommands, StackCommandsError};
pub use state::{
    AgentState, ChangeAction, EntityKind, FogonId, InvalidStateValue, NewAgent, NewProject,
    NewRegistryRepo, NewRuntime, NewSyncRun, NewWorkflow, ProjectState, RegistryRepoState,
    RemoteId, RuntimeState, StateScope, SyncChange, SyncOutcome, SyncRun, Timestamp, WorkflowState,
};
