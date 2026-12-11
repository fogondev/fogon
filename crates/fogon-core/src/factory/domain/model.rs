use std::fmt;

use super::{AllowRule, Billing, Price, StackCommands};
use crate::shared::domain::{Name, Secret};

/// The validated configuration of a factory. It can only be built by `load_factory`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Factory {
    pub(crate) orchestrator: Orchestrator,
    pub(crate) providers: Vec<Provider>,
    pub(crate) billing: Vec<Billing>,
    pub(crate) pricing: Vec<(String, Price)>,
    pub(crate) runtimes: Vec<Runtime>,
    pub(crate) allow: Vec<(Name, Vec<AllowRule>)>,
    pub(crate) agent_profiles: Vec<AgentProfile>,
    pub(crate) projects: Vec<Project>,
    pub(crate) human: Human,
    pub(crate) memory_repo: Option<String>,
    pub(crate) attribution: bool,
    pub(crate) stack_commands: StackCommands,
    pub(crate) telemetry: Option<bool>,
}

impl Factory {
    /// The orchestrator and how to reach it.
    #[must_use]
    pub fn orchestrator(&self) -> &Orchestrator {
        &self.orchestrator
    }

    /// Providers, in file order.
    #[must_use]
    pub fn providers(&self) -> &[Provider] {
        &self.providers
    }

    /// How a listed provider is billed; `api` when it is not listed.
    #[must_use]
    pub fn billing(&self, provider: Provider) -> Billing {
        self.providers
            .iter()
            .position(|p| *p == provider)
            .and_then(|i| self.billing.get(i))
            .copied()
            .unwrap_or_default()
    }

    /// The `pricing` overrides: model id and price, in file order.
    #[must_use]
    pub fn pricing(&self) -> &[(String, Price)] {
        &self.pricing
    }

    /// Runtimes, in file order.
    #[must_use]
    pub fn runtimes(&self) -> &[Runtime] {
        &self.runtimes
    }

    /// The agent profiles (D104), in file order.
    #[must_use]
    pub fn agent_profiles(&self) -> &[AgentProfile] {
        &self.agent_profiles
    }

    /// The providers whose agents run on `runtime`: the declared agent profiles' (D105).
    #[must_use]
    pub fn providers_on(&self, runtime: &Name) -> Vec<Provider> {
        let mut providers: Vec<Provider> = Vec::new();
        for profile in self.agent_profiles.iter().filter(|p| &p.runtime == runtime) {
            if !providers.contains(&profile.provider) {
                providers.push(profile.provider);
            }
        }
        providers
    }

    /// What the human allowed for a project's agent from an approval card (D59), in file order.
    #[must_use]
    pub fn allow_of(&self, project: &Name) -> &[AllowRule] {
        self.allow
            .iter()
            .find(|(name, _)| name == project)
            .map_or(&[], |(_, rules)| rules.as_slice())
    }

    /// Every project's allow list, in file order.
    #[must_use]
    pub fn allow(&self) -> &[(Name, Vec<AllowRule>)] {
        &self.allow
    }

    /// The profile a project's agent runs with.
    #[must_use]
    pub fn profile_of(&self, project: &Project) -> Option<&AgentProfile> {
        self.agent_profiles
            .iter()
            .find(|profile| profile.name == project.agent_profile)
    }

    /// Projects, in file order.
    #[must_use]
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// Preferences of the human.
    #[must_use]
    pub fn human(&self) -> &Human {
        &self.human
    }

    /// URL of the memory repository, when configured.
    #[must_use]
    pub fn memory_repo(&self) -> Option<&str> {
        self.memory_repo.as_deref()
    }

    /// Whether the agents carry Fogón's attribution in commits and pull requests (D49): on
    /// unless the file says `attribution: false`.
    #[must_use]
    pub fn attribution(&self) -> bool {
        self.attribution
    }

    /// The project's toolchain commands (`stack_commands` of the file); none when absent.
    #[must_use]
    pub fn stack_commands(&self) -> &StackCommands {
        &self.stack_commands
    }

    /// The answer to the usage-data question (D50), when the file has one. Nothing is sent in this
    /// version: the answer is only stored.
    #[must_use]
    pub fn telemetry(&self) -> Option<bool> {
        self.telemetry
    }
}

/// Kind of orchestrator (D5, D27).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrchestratorKind {
    /// Multica.
    Multica,
}

/// The orchestrator section, after `${VAR}` substitution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Orchestrator {
    pub(crate) kind: OrchestratorKind,
    pub(crate) url: String,
    pub(crate) token: TokenSource,
    pub(crate) workspace: String,
}

/// Where the orchestrator's API token comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenSource {
    /// `orchestrator.token: ${VAR}`: the value of the variable, already read.
    Environment {
        /// The variable's name.
        variable: String,
        /// Its value.
        secret: Secret,
    },
    /// `orchestrator.token` is absent: the system keychain, read when the adapter is built.
    CredentialStore,
}

impl Orchestrator {
    /// The kind of orchestrator.
    #[must_use]
    pub fn kind(&self) -> OrchestratorKind {
        self.kind
    }

    /// Base URL, not yet checked by the adapter that will use it.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where the API token comes from.
    #[must_use]
    pub fn token(&self) -> &TokenSource {
        &self.token
    }

    /// Workspace slug.
    #[must_use]
    pub fn workspace(&self) -> &str {
        &self.workspace
    }
}

/// An agent provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    /// Claude Code.
    ClaudeCode,
    /// Codex.
    Codex,
    /// Gemini.
    Gemini,
}

impl Provider {
    /// Parses the id used in `factory.yaml`.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "claude-code" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            "gemini" => Some(Self::Gemini),
            _ => None,
        }
    }

    /// The id used in `factory.yaml`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
        }
    }

    /// Whether the provider loads a skill from its own directory when the task needs it. One that
    /// does not gets the skills inlined in the `guided` prompt (D104).
    #[must_use]
    pub fn loads_skills_on_demand(self) -> bool {
        matches!(self, Self::ClaudeCode)
    }
}

/// Kind of runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    /// The machine Fogón runs on.
    Host,
}

impl RuntimeKind {
    /// Parses the id used in `factory.yaml`.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "host" => Some(Self::Host),
            _ => None,
        }
    }

    /// The id used in `factory.yaml`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Host => "host",
        }
    }
}

/// A place where agents run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    /// Unique name.
    pub name: Name,
    /// Kind of runtime.
    pub kind: RuntimeKind,
    /// Host name the orchestrator daemon of that machine registers with.
    pub machine: Option<String>,
}

/// A low/medium/high setting of an agent (D18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    /// Low.
    Low,
    /// Medium (the default).
    #[default]
    Medium,
    /// High.
    High,
}

impl Level {
    /// Parses `low`, `medium` or `high`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    /// The word used in `factory.yaml`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// How much structure the base prompt of an agent carries (D104).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HarnessProfile {
    /// Goal, reasons and done criteria, no fixed process: for frontier models (the default).
    #[default]
    Lean,
    /// A little more structure, for small models (a local Qwen, for example).
    Guided,
}

impl HarnessProfile {
    /// The profile an agent profile gets when it does not say `harness` (D104): `lean` when the
    /// model is a frontier model of a provider Fogón knows, `guided` for anything else (a local
    /// or unknown model, such as a Qwen behind a gateway). No `model` means the provider's own
    /// default, which is a frontier model. An explicit `harness` always wins over this rule.
    #[must_use]
    pub fn default_for(provider: Provider, model: Option<&str>) -> Self {
        let Some(model) = model else {
            return Self::Lean;
        };
        let model = model.trim().to_ascii_lowercase();
        let starts = |prefixes: &[&str]| prefixes.iter().any(|p| model.starts_with(p));
        let frontier = match provider {
            Provider::ClaudeCode => starts(&[
                "claude-", "opus", "sonnet", "haiku", "fable", "best", "default",
            ]),
            Provider::Codex => starts(&["gpt-", "codex-", "o1", "o3", "o4"]),
            Provider::Gemini => starts(&["gemini-"]),
        };
        if frontier { Self::Lean } else { Self::Guided }
    }

    /// Parses `lean` or `guided`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "lean" => Some(Self::Lean),
            "guided" => Some(Self::Guided),
            _ => None,
        }
    }

    /// The word used in `factory.yaml`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Lean => "lean",
            Self::Guided => "guided",
        }
    }
}

/// An agent profile (D104): what runs a project's agent. Declared once per machine or factory;
/// each project picks one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProfile {
    /// Unique name.
    pub name: Name,
    /// Provider that runs it.
    pub provider: Provider,
    /// Name of the runtime it runs on.
    pub runtime: Name,
    /// Model id; the runtime's own default when absent.
    pub model: Option<String>,
    /// Reasoning effort; the provider's own default when absent.
    pub effort: Option<Level>,
    /// How much structure the base prompt carries.
    pub harness: HarnessProfile,
    /// The real limits of a run, shown to the agent (D103); none when the profile sets none.
    pub limits: Option<Limits>,
    /// What the agent does with its limits (only said when there are limits).
    pub pace: Pace,
}

/// The smallest token budget `limits.tokens` accepts. The meter counts every message of the
/// session, cache reads included, so a smaller visible budget is spent in a handful of calls and
/// makes the model stop early and write hand-off notes nobody reads (D103).
pub const MIN_LIMIT_TOKENS: u64 = 100_000;
/// The largest token budget `limits.tokens` accepts (a typo guard, not a policy).
pub const MAX_LIMIT_TOKENS: u64 = 1_000_000_000;
/// The smallest deadline `limits.minutes` accepts, for the same reason as [`MIN_LIMIT_TOKENS`].
pub const MIN_LIMIT_MINUTES: u64 = 5;
/// The largest deadline `limits.minutes` accepts: one day.
pub const MAX_LIMIT_MINUTES: u64 = 1_440;

/// The limits of one run of a project's agent (D103): a token budget and a wall-clock deadline,
/// each optional. They are real: the turn meter shows them to the agent against what it used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Tokens per task run (the count `fogon eval run` records); none for no limit.
    pub tokens: Option<u64>,
    /// Minutes of wall-clock per run, from the first entry of its session; none for no limit.
    pub minutes: Option<u64>,
}

/// What the agent does with the limits it can see (D103).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pace {
    /// Finish as soon as the done criteria hold; do not spend the budget for its own sake.
    FinishFast,
    /// Use what the task needs, checking the work instead of stopping early (the default).
    #[default]
    UseBudget,
}

impl Pace {
    /// Parses `finish_fast` or `use_budget`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "finish_fast" => Some(Self::FinishFast),
            "use_budget" => Some(Self::UseBudget),
            _ => None,
        }
    }

    /// The word used in `factory.yaml`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::FinishFast => "finish_fast",
            Self::UseBudget => "use_budget",
        }
    }
}

/// A repository of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// Repository URL (stored, not used yet).
    pub url: String,
    /// Whether this is the home repo (D21).
    pub home: bool,
}

/// A project the brigade works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Unique name.
    pub name: Name,
    /// Repositories; exactly one is the home repo.
    pub repos: Vec<Repo>,
    /// The agent profile of the project's one agent (D105).
    pub agent_profile: Name,
    /// What "done" means for the project's tasks unless a task says otherwise (S5).
    pub done_criteria: Vec<String>,
    /// The branch pull requests target and the check reads required checks of (`develop` unless the file says otherwise).
    pub base_branch: String,
}

/// A language tag such as `es`, `es-AR` or `en`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageTag(String);

impl LanguageTag {
    /// Parses a tag: a lowercase 2–3 letter language, optionally followed by `-` and subtags of
    /// 2–8 ASCII letters or digits.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split('-');
        let language = parts.next()?;
        let language_ok =
            (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
        let subtags_ok = parts.all(|part| {
            (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        });
        (language_ok && subtags_ok).then(|| Self(value.to_owned()))
    }

    /// The tag as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// How the tag is written in agent instructions: the English name of the language
    /// (`Spanish`), followed by the tag in parentheses when it has more than the language
    /// (`Spanish (es-AR)`); an unknown language is the tag itself.
    #[must_use]
    pub fn english_name(&self) -> String {
        let (language, rest) = match self.0.split_once('-') {
            Some((language, _)) => (language, true),
            None => (self.0.as_str(), false),
        };
        let name = match language {
            "en" => "English",
            "es" => "Spanish",
            "pt" => "Portuguese",
            "fr" => "French",
            "de" => "German",
            "it" => "Italian",
            _ => return self.0.clone(),
        };
        if rest {
            format!("{name} ({})", self.0)
        } else {
            name.to_owned()
        }
    }
}

impl fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Default for LanguageTag {
    fn default() -> Self {
        Self("en".to_owned())
    }
}

/// Preferences of the human (D45). Stored only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Human {
    /// Preferred language.
    pub language: LanguageTag,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_follow_the_documented_shape() {
        for ok in ["es", "en", "es-AR", "pt-br", "zh-Hant-TW", "ast"] {
            assert!(LanguageTag::parse(ok).is_some(), "{ok}");
        }
        for bad in [
            "",
            "e",
            "english",
            "EN",
            "es-",
            "-es",
            "es_AR",
            "es-A",
            "es-toolongsub",
            "es AR",
        ] {
            assert!(LanguageTag::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(LanguageTag::default().to_string(), "en");
    }

    #[test]
    fn language_names_are_english() {
        let name =
            |tag: &str| LanguageTag::parse(tag).map_or_else(String::new, |tag| tag.english_name());
        assert_eq!(name("es"), "Spanish");
        assert_eq!(name("es-AR"), "Spanish (es-AR)");
        assert_eq!(name("en"), "English");
        assert_eq!(name("pt-br"), "Portuguese (pt-br)");
        assert_eq!(name("fr"), "French");
        assert_eq!(name("de"), "German");
        assert_eq!(name("it"), "Italian");
        assert_eq!(name("ja"), "ja");
        assert_eq!(name("zh-Hant-TW"), "zh-Hant-TW");
    }

    #[test]
    fn ids_round_trip() {
        for id in ["claude-code", "codex", "gemini"] {
            assert_eq!(Provider::parse(id).map(Provider::id), Some(id));
        }
        assert_eq!(Provider::parse("x"), None);
        assert_eq!(Level::parse("high"), Some(Level::High));
        assert_eq!(Level::parse("low"), Some(Level::Low));
        assert_eq!(Level::parse("x"), None);
    }

    #[test]
    fn the_default_harness_is_lean_for_frontier_models_and_guided_for_the_rest() {
        use HarnessProfile::{Guided, Lean};
        let table = [
            // No model: the provider's own default, a frontier model.
            (Provider::ClaudeCode, None, Lean),
            (Provider::Codex, None, Lean),
            (Provider::Gemini, None, Lean),
            (Provider::ClaudeCode, Some("opus"), Lean),
            (Provider::ClaudeCode, Some("Sonnet"), Lean),
            (Provider::ClaudeCode, Some("claude-opus-4-7"), Lean),
            (Provider::Codex, Some("gpt-5-codex"), Lean),
            (Provider::Gemini, Some("gemini-2.5-pro"), Lean),
            // A local or unknown model behind the provider's CLI.
            (Provider::ClaudeCode, Some("qwen3-coder:30b"), Guided),
            (Provider::ClaudeCode, Some("my-finetune"), Guided),
            (Provider::Codex, Some("qwen2.5-coder"), Guided),
            (Provider::Gemini, Some("gemma-3"), Guided),
        ];
        for (provider, model, want) in table {
            assert_eq!(
                HarnessProfile::default_for(provider, model),
                want,
                "{provider:?} {model:?}"
            );
        }
    }

    #[test]
    fn only_claude_code_loads_skills_on_demand() {
        assert!(Provider::ClaudeCode.loads_skills_on_demand());
        assert!(!Provider::Codex.loads_skills_on_demand());
        assert!(!Provider::Gemini.loads_skills_on_demand());
    }
}
