//! The configuration of a factory: unvalidated drafts and the validated model.

mod draft;
mod model;
mod permissions;
mod price;
mod state;

pub use draft::{
    AgentProfileDraft, AllowDraft, FactoryDraft, HumanDraft, LimitsDraft, OrchestratorDraft,
    PriceDraft, ProjectAllowDraft, ProjectDraft, RepoDraft, RuntimeDraft,
};
pub use model::{
    AgentProfile, Factory, HarnessProfile, Human, LanguageTag, Level, Limits, MAX_LIMIT_MINUTES,
    MAX_LIMIT_TOKENS, MIN_LIMIT_MINUTES, MIN_LIMIT_TOKENS, Orchestrator, OrchestratorKind, Pace,
    Project, Provider, Repo, Runtime, RuntimeKind, TokenSource,
};
pub use permissions::{
    AllowRule, GRANTABLE_MULTICA, GhCommands, GitScope, MulticaCommands, MulticaCommandsError,
    StackCommands, StackCommandsError,
};
pub use price::{Billing, Price, PriceError, parse_micro_usd};
pub use state::{
    AgentState, ChangeAction, EntityKind, FogonId, InvalidStateValue, NewAgent, NewProject,
    NewRegistryRepo, NewRuntime, NewSyncRun, NewWorkflow, ProjectState, RegistryRepoState,
    RemoteId, RuntimeState, StateScope, SyncChange, SyncOutcome, SyncRun, Timestamp, WorkflowState,
};
