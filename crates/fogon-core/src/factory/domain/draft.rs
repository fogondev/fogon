/// The configuration as a source parsed it, before any validation.
///
/// Plain data that mirrors `factory.yaml`: an adapter fills it in, `load_factory` turns it into a
/// validated [`Factory`](super::Factory). Nothing here is checked; `${VAR}` references are still
/// unresolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactoryDraft {
    /// The `orchestrator` section.
    pub orchestrator: OrchestratorDraft,
    /// The `providers` list.
    pub providers: Vec<String>,
    /// The `runtimes` list.
    pub runtimes: Vec<RuntimeDraft>,
    /// The `agents` list.
    pub agents: Vec<AgentDraft>,
    /// The `projects` list.
    pub projects: Vec<ProjectDraft>,
    /// The `human` section, when present.
    pub human: Option<HumanDraft>,
    /// `memory.repo`, when the `memory` section is present.
    pub memory_repo: Option<String>,
    /// The top-level `attribution` key; absent means on (D49).
    pub attribution: Option<bool>,
}

/// The `orchestrator` section, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrchestratorDraft {
    /// Orchestrator type (`multica`).
    pub kind: String,
    /// Base URL; may hold `${VAR}` references.
    pub url: String,
    /// Token; must be a single `${VAR}` reference.
    pub token: String,
    /// Workspace slug; may hold `${VAR}` references.
    pub workspace: String,
}

/// One entry of `runtimes`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeDraft {
    /// Runtime name.
    pub name: String,
    /// Runtime type; `host` when omitted.
    pub kind: Option<String>,
    /// Host name of the machine.
    pub machine: Option<String>,
}

/// One entry of `agents`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentDraft {
    /// Agent name.
    pub name: String,
    /// Name in the orchestrator.
    pub display_name: Option<String>,
    /// Role id.
    pub role: String,
    /// Provider id.
    pub provider: String,
    /// Name of a runtime.
    pub runtime: String,
    /// Free text.
    pub personality: Option<String>,
    /// `low`, `medium` or `high`.
    pub autonomy: Option<String>,
    /// `low`, `medium` or `high`.
    pub verbosity: Option<String>,
    /// `low`, `medium` or `high`.
    pub strictness: Option<String>,
}

/// One entry of `projects`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectDraft {
    /// Project name.
    pub name: String,
    /// Repositories of the project.
    pub repos: Vec<RepoDraft>,
    /// Names of the agents on the team.
    pub team: Vec<String>,
}

/// One entry of a project's `repos`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoDraft {
    /// Repository URL.
    pub url: String,
    /// Whether it is the home repo; `false` when omitted.
    pub home: Option<bool>,
}

/// The `human` section, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HumanDraft {
    /// Preferred language tag; `en` when omitted.
    pub language: Option<String>,
}
