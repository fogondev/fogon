use super::agent::AgentName;
use super::error::DomainError;
use super::guardrails::Guardrails;
use super::key::KeyPrefix;
use super::run::Requirements;
use super::workspace::WorkspaceName;

/// Runs a project may have active at once unless its configuration says otherwise.
pub const DEFAULT_MAX_CONCURRENT_RUNS: u32 = 1;
/// Minutes a run may take when the profile sets no `limits` (the watchdog's base).
pub const DEFAULT_MAX_RUN_MINUTES: u32 = 240;

/// What the project's agent needs from a runtime: the part of the profile the queue reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProfile {
    /// The provider that must run it (`claude-code`).
    pub provider: String,
    /// The runtime that must run it; it also pins the provider session to that runtime.
    pub runtime: Option<String>,
    /// A label the runtime must have.
    pub label: Option<String>,
    /// Whether a run lost with its runtime is queued again.
    pub retry_lost: bool,
    /// The profile's `limits.minutes` (D103).
    pub limits_minutes: Option<u32>,
    /// The profile's `limits.tokens` (D103, D133): the runtime stops the run at 120 % of it.
    pub limits_tokens: Option<u64>,
    /// The model the agent runs with; the provider's own default when absent.
    pub model: Option<String>,
    /// The reasoning effort (`low`, `medium`, `high`); the provider's default when absent.
    pub effort: Option<String>,
    /// The system prompt rendered when the configuration was applied (base prompt plus the
    /// harness profile, D133); the orchestrator serves it to every run of the project.
    pub system_prompt: Option<String>,
}

impl AgentProfile {
    /// A profile for `provider` with no pin, no label and no limits.
    #[must_use]
    pub fn new(provider: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            runtime: None,
            label: None,
            retry_lost: false,
            limits_minutes: None,
            limits_tokens: None,
            model: None,
            effort: None,
            system_prompt: None,
        }
    }

    /// What a run of this profile asks of a runtime.
    #[must_use]
    pub fn requirements(&self) -> Requirements {
        Requirements {
            provider: self.provider.clone(),
            runtime: self.runtime.clone(),
            label: self.label.clone(),
        }
    }

    /// The minutes the watchdog counts from.
    #[must_use]
    pub fn max_minutes(&self) -> u32 {
        self.limits_minutes.unwrap_or(DEFAULT_MAX_RUN_MINUTES)
    }
}

/// A repository of a project: the runtime clones each one into the ticket's workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// Its URL.
    pub url: String,
    /// Whether it is the home repository (project memory and decisions).
    pub home: bool,
}

/// A project as the orchestrator keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its name: unique across the whole orchestrator (D148).
    pub name: String,
    /// The workspace it belongs to; `default` unless set.
    pub workspace: WorkspaceName,
    /// The prefix of its ticket keys: unique across the orchestrator, and fixed once it has tickets.
    pub key_prefix: KeyPrefix,
    /// Active runs it may have at once.
    pub max_concurrent_runs: u32,
    /// Its repositories.
    pub repos: Vec<Repo>,
    /// Its agent.
    pub profile: AgentProfile,
    /// The agent that takes its tickets unless one names another; none until the project is
    /// applied (D138).
    pub default_agent: Option<AgentName>,
    /// What the platform enforces around every run of the project (S8); an agent's own layer
    /// merges with it ([`Guardrails::layered`]).
    pub guardrails: Guardrails,
}

impl Project {
    /// A project with the default concurrency.
    #[must_use]
    pub fn new(name: &str, key_prefix: KeyPrefix, profile: AgentProfile) -> Self {
        Self {
            name: name.to_owned(),
            workspace: WorkspaceName::default(),
            key_prefix,
            max_concurrent_runs: DEFAULT_MAX_CONCURRENT_RUNS,
            repos: Vec::new(),
            profile,
            default_agent: None,
            guardrails: Guardrails::default(),
        }
    }

    /// Checks what a store must not keep.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] when its guardrails are not valid.
    pub fn validate(&self) -> Result<(), DomainError> {
        self.guardrails.validate()
    }

    /// The same project in another workspace.
    #[must_use]
    pub fn in_workspace(mut self, workspace: WorkspaceName) -> Self {
        self.workspace = workspace;
        self
    }
}
