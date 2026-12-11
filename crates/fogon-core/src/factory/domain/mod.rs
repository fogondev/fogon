//! The configuration of a factory: unvalidated drafts and the validated model.

mod draft;
mod model;
mod permissions;
mod price;
mod state;

pub use draft::{
    AgentProfileDraft, AllowDraft, FactoryDraft, HumanDraft, LimitsDraft, LocalRuntimeDraft,
    OrchestratorDraft, PriceDraft, ProjectAllowDraft, ProjectDraft, RepoDraft,
};
pub use model::{
    AgentProfile, DEFAULT_MAX_CONCURRENT, Factory, HarnessProfile, Human, LanguageTag,
    LauncherKind, Level, Limits, LocalRuntime, MAX_CONCURRENT_LIMIT, MAX_LIMIT_MINUTES,
    MAX_LIMIT_TOKENS, MIN_LIMIT_MINUTES, MIN_LIMIT_TOKENS, Orchestrator, OrchestratorMode, Pace,
    Project, Provider, Repo,
};
pub use permissions::{
    AllowRule, GRANTABLE_MULTICA, GhCommands, GitScope, MulticaCommands, MulticaCommandsError,
    StackCommands, StackCommandsError,
};
pub use price::{Billing, Price, PriceError, parse_micro_usd};
pub use state::{
    AgentState, ChangeAction, EntityKind, FogonId, InvalidStateValue, NewAgent, NewProject,
    NewRegistryRepo, NewRuntime, NewSyncRun, NewWorkflow, ProjectState, RegistryRepoState,
    RemoteId, RuntimeKind, RuntimeState, StateScope, SyncChange, SyncOutcome, SyncRun, Timestamp,
    WorkflowState,
};
