use super::key::KeyPrefix;
use super::run::Requirements;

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

/// A project as the orchestrator keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its name.
    pub name: String,
    /// The prefix of its ticket keys: unique, and fixed once it has tickets.
    pub key_prefix: KeyPrefix,
    /// Active runs it may have at once.
    pub max_concurrent_runs: u32,
    /// Its agent.
    pub profile: AgentProfile,
}

impl Project {
    /// A project with the default concurrency.
    #[must_use]
    pub fn new(name: &str, key_prefix: KeyPrefix, profile: AgentProfile) -> Self {
        Self {
            name: name.to_owned(),
            key_prefix,
            max_concurrent_runs: DEFAULT_MAX_CONCURRENT_RUNS,
            profile,
        }
    }
}
