//! The configuration of a factory: unvalidated drafts and the validated model.

mod draft;
mod model;

pub use draft::{
    AgentDraft, FactoryDraft, HumanDraft, OrchestratorDraft, ProjectDraft, RepoDraft, RuntimeDraft,
};
pub use model::{
    Agent, Factory, Human, LanguageTag, Level, Orchestrator, OrchestratorKind, Project, Provider,
    Repo, Role, Runtime, RuntimeKind,
};
