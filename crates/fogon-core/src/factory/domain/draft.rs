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
    /// `billing` of each provider, by position in `providers`; missing or `None` means `api`.
    pub provider_billing: Vec<Option<String>>,
    /// The `pricing` map, in file order.
    pub pricing: Vec<PriceDraft>,
    /// The `runtimes` list.
    pub runtimes: Vec<RuntimeDraft>,
    /// The `agents` list.
    pub agents: Vec<AgentDraft>,
    /// The `agent_profiles` list.
    pub agent_profiles: Vec<AgentProfileDraft>,
    /// The `projects` list.
    pub projects: Vec<ProjectDraft>,
    /// The `human` section, when present.
    pub human: Option<HumanDraft>,
    /// `memory.repo`, when the `memory` section is present.
    pub memory_repo: Option<String>,
    /// The top-level `attribution` key; absent means on (D49).
    pub attribution: Option<bool>,
    /// The top-level `stack_commands` list: the project's toolchain commands for the roles that
    /// ask for them (`fogon permissions install`, the brigade view). Absent means none.
    pub stack_commands: Option<Vec<String>>,
    /// The top-level `telemetry` key (D50): the answer to the usage-data question. Only stored.
    pub telemetry: Option<bool>,
    /// The top-level `routing` key: `on` (the default) or `off`, as written. Validated on load.
    pub routing: Option<String>,
}

/// The `orchestrator` section, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrchestratorDraft {
    /// Orchestrator type (`multica`).
    pub kind: String,
    /// Base URL; may hold `${VAR}` references.
    pub url: String,
    /// Token; when present it must be a single `${VAR}` reference. Absent means the system
    /// keychain.
    pub token: Option<String>,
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
    /// The `allow` list: programs and `multica` words the human allowed for this agent.
    pub allow: Vec<AllowDraft>,
}

/// One entry of `agent_profiles`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentProfileDraft {
    /// Profile name.
    pub name: String,
    /// Provider id.
    pub provider: String,
    /// Name of a runtime.
    pub runtime: String,
    /// Model id.
    pub model: Option<String>,
    /// `low`, `medium` or `high`.
    pub effort: Option<String>,
    /// `lean` (the default) or `guided`.
    pub harness: Option<String>,
}

/// One entry of an agent's `allow`, unvalidated: `{command: <program>}` or `{multica: <words>}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowDraft {
    /// The program, when the entry has the `command` key.
    pub command: Option<String>,
    /// The `multica` words, when the entry has the `multica` key.
    pub multica: Option<String>,
}

/// One entry of `projects`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectDraft {
    /// Project name.
    pub name: String,
    /// Repositories of the project.
    pub repos: Vec<RepoDraft>,
    /// Name of the agent profile of the project's agent.
    pub agent_profile: Option<String>,
    /// Default done criteria of the project's tasks.
    pub done_criteria: Vec<String>,
    /// Names of the agents on the team (old brigade).
    pub team: Vec<String>,
    /// `ci` or `devops`; `ci` when absent.
    pub integration_gate: Option<String>,
    /// The branch the CI gate pins; `develop` when absent.
    pub base_branch: Option<String>,
}

/// One entry of a project's `repos`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoDraft {
    /// Repository URL.
    pub url: String,
    /// Whether it is the home repo; `false` when omitted.
    pub home: Option<bool>,
}

/// One entry of `pricing`, unvalidated: the four prices as the decimal text of the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PriceDraft {
    /// Model id.
    pub model: String,
    /// USD per million input tokens; `None` when the key is missing.
    pub input: Option<String>,
    /// USD per million output tokens.
    pub output: Option<String>,
    /// USD per million cache-read tokens.
    pub cache_read: Option<String>,
    /// USD per million cache-write tokens.
    pub cache_write: Option<String>,
}

/// The `human` section, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HumanDraft {
    /// Preferred language tag; `en` when omitted.
    pub language: Option<String>,
}
