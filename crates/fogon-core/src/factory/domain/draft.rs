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
    /// The `allow` map: what the human allowed for each project's agent (D59).
    pub allow: Vec<ProjectAllowDraft>,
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
    /// The top-level `stack_commands` list: the project's toolchain commands for the agents that
    /// ask for them (`fogon permissions install`). Absent means none.
    pub stack_commands: Option<Vec<String>>,
    /// The top-level `telemetry` key (D50): the answer to the usage-data question. Only stored.
    pub telemetry: Option<bool>,
}

/// The `orchestrator` section, unvalidated. Absent in the file means local mode with the defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrchestratorDraft {
    /// `local` (the default) or `remote`.
    pub mode: Option<String>,
    /// Base URL of a remote orchestrator; may hold `${VAR}` references.
    pub url: Option<String>,
    /// The `runtime` block of local mode, when present.
    pub runtime: Option<LocalRuntimeDraft>,
}

/// The `orchestrator.runtime` block, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalRuntimeDraft {
    /// `sbx` (the default) or `host`.
    pub launcher: Option<String>,
    /// Runs at once.
    pub max_concurrent: Option<i64>,
}

/// One entry of `agent_profiles`, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentProfileDraft {
    /// Profile name.
    pub name: String,
    /// Provider id.
    pub provider: String,
    /// Name of the runtime it must run on, when pinned.
    pub runtime: Option<String>,
    /// Model id.
    pub model: Option<String>,
    /// `low`, `medium` or `high`.
    pub effort: Option<String>,
    /// `lean` (the default) or `guided`.
    pub harness: Option<String>,
    /// The limits of a run, when set.
    pub limits: Option<LimitsDraft>,
    /// `use_budget` (the default) or `finish_fast`.
    pub pace: Option<String>,
}

/// The `limits` of an agent profile, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitsDraft {
    /// Token budget per task run.
    pub tokens: Option<i64>,
    /// Wall-clock deadline per run, in minutes.
    pub minutes: Option<i64>,
}

/// What the human allowed for one project's agent, unvalidated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectAllowDraft {
    /// The project's name.
    pub project: String,
    /// Its entries.
    pub rules: Vec<AllowDraft>,
}

/// One entry of an `allow` list, unvalidated: `{command: <program>}` or `{multica: <words>}`.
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
    /// The branch pull requests target; `develop` when absent.
    pub base_branch: Option<String>,
    /// The prefix of the ticket keys; derived from the name when absent.
    pub key_prefix: Option<String>,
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
