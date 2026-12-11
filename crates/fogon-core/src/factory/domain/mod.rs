//! The configuration of a factory: unvalidated drafts and the validated model.

mod draft;
mod model;
mod permissions;
mod price;
mod state;

pub use draft::{
    AgentDraft, AgentProfileDraft, AllowDraft, FactoryDraft, HumanDraft, OrchestratorDraft,
    PriceDraft, ProjectDraft, RepoDraft, RuntimeDraft,
};
pub use model::{
    Agent, AgentProfile, Factory, HarnessProfile, Human, IntegrationGate, LanguageTag, Level,
    Orchestrator, OrchestratorKind, Project, Provider, Repo, Role, Runtime, RuntimeKind,
    TokenSource,
};
pub use permissions::{
    AllowRule, GRANTABLE_MULTICA, GhCommands, GitScope, MulticaCommands, MulticaCommandsError,
    RolePermissions, StackCommands, StackCommandsError,
};
pub use price::{Billing, Price, PriceError, parse_micro_usd};
pub use state::{
    AgentState, ChangeAction, EntityKind, FogonId, InvalidStateValue, NewAgent, NewProject,
    NewRegistryRepo, NewRuntime, NewSyncRun, NewWorkflow, ProjectState, RegistryRepoState,
    RemoteId, RuntimeState, StateScope, SyncChange, SyncOutcome, SyncRun, Timestamp, WorkflowState,
};
