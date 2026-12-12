use std::fmt;

use super::ports::{Environment, FactorySource, FactorySourceError};
use super::substitution::{self, Piece, TemplateError};
use crate::factory::domain::{
    AgentProfile, AgentProfileDraft, AllowDraft, AllowRule, Billing, Factory, FactoryDraft,
    HarnessProfile, Human, LanguageTag, LauncherKind, Level, Limits, LimitsDraft, LocalRuntime,
    MAX_CONCURRENT_LIMIT, MAX_LIMIT_MINUTES, MAX_LIMIT_TOKENS, MIN_LIMIT_MINUTES, MIN_LIMIT_TOKENS,
    Orchestrator, OrchestratorDraft, OrchestratorMode, Pace, Price, PriceDraft, Project,
    ProjectAllowDraft, ProjectDraft, Provider, Repo, StackCommands, StackCommandsError,
    parse_micro_usd,
};
use crate::shared::domain::{
    InvalidName, Name, check_repo_url, is_program_name, quote, valid_branch,
};

const PROVIDERS: &str = "claude-code, codex, gemini";
/// Most characters of a model id.
const MAX_MODEL: usize = 100;
/// Most done criteria of a project, and most characters of one.
const MAX_DONE_CRITERIA: usize = 20;
const MAX_CRITERION: usize = 300;

/// One problem found in the configuration: where, and what.
///
/// The message never holds an environment value, and holds text from the file only quoted
/// (escaped and truncated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigIssue {
    /// Field path such as `agents[1].runtime` (0-based index).
    pub path: String,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ConfigIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Why the factory could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadFactoryError {
    /// The source could not be read or parsed.
    #[error(transparent)]
    Source(#[from] FactorySourceError),
    /// The configuration is read but breaks rules. Every problem found, in file order.
    #[error("{}", join(.0))]
    Invalid(Vec<ConfigIssue>),
}

fn join(issues: &[ConfigIssue]) -> String {
    issues
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Loads the configuration from `source`, resolves `${VAR}` references through `env` and
/// validates it. Every problem is reported, not only the first.
///
/// # Errors
///
/// [`LoadFactoryError::Source`] when the source fails, [`LoadFactoryError::Invalid`] with every
/// issue otherwise.
pub fn load_factory(
    source: &dyn FactorySource,
    env: &dyn Environment,
) -> Result<Factory, LoadFactoryError> {
    let draft = source.load()?;
    validate(draft, env).map_err(LoadFactoryError::Invalid)
}

pub(super) fn validate(
    draft: FactoryDraft,
    env: &dyn Environment,
) -> Result<Factory, Vec<ConfigIssue>> {
    let mut v = Validator {
        env,
        issues: Vec::new(),
    };
    let orchestrator = v.orchestrator(&draft.orchestrator);
    let (providers, billing) = v.providers(&draft);
    let pricing = v.pricing(&draft.pricing);
    // Definitions left `factory.yaml` (D151): without profiles, projects fall back to one made
    // from the first provider.
    let fallback;
    let profile_drafts = match (draft.agent_profiles.is_empty(), draft.providers.first()) {
        (true, Some(provider)) => {
            fallback = [AgentProfileDraft {
                name: super::init::DEFAULT_PROFILE.to_owned(),
                provider: provider.clone(),
                ..AgentProfileDraft::default()
            }];
            &fallback[..]
        }
        _ => &draft.agent_profiles[..],
    };
    let agent_profiles = v.agent_profiles(profile_drafts, &providers);
    let (projects, key_prefixes) = v.projects(&draft.projects, &agent_profiles);
    let allow = v.project_allow(&draft.allow);
    let human = v.human(draft.human.and_then(|human| human.language));
    let memory_repo = v.memory_repo(draft.memory_repo.as_deref());
    let stack_commands = v.stack_commands(draft.stack_commands.as_deref());
    match (orchestrator, human) {
        (Some(orchestrator), Some(human)) if v.issues.is_empty() => Ok(Factory {
            orchestrator,
            providers,
            billing,
            pricing,
            allow,
            agent_profiles,
            projects,
            key_prefixes,
            human,
            memory_repo,
            attribution: draft.attribution.unwrap_or(true),
            stack_commands,
            telemetry: draft.telemetry,
            folder_projects: Vec::new(),
        }),
        _ => Err(v.issues),
    }
}

struct Validator<'a> {
    env: &'a dyn Environment,
    issues: Vec<ConfigIssue>,
}

impl Validator<'_> {
    fn issue(&mut self, path: &str, message: impl Into<String>) {
        self.issues.push(ConfigIssue {
            path: path.to_owned(),
            message: message.into(),
        });
    }

    /// Text that must not hold environment references. `false` (and an issue) when it does.
    fn plain(&mut self, path: &str, value: &str) -> bool {
        if value.contains("${") {
            self.issue(
                path,
                "environment variable references are only allowed in orchestrator.url",
            );
            return false;
        }
        true
    }

    fn name(&mut self, path: &str, value: &str) -> Option<Name> {
        if !self.plain(path, value) {
            return None;
        }
        match value.parse::<Name>() {
            Ok(name) => Some(name),
            Err(error) => {
                let reason = match error {
                    InvalidName::Empty => "a name cannot be empty",
                    InvalidName::TooLong(_) => "a name has at most 63 characters",
                    InvalidName::BadStart(_) => "a name must start with a lowercase letter",
                    InvalidName::BadEnd(_) => "a name cannot end with '-'",
                    InvalidName::BadCharacter(_) => "a name only allows a-z, 0-9 and '-'",
                };
                self.issue(path, format!("invalid name {}: {reason}", quote(value)));
                None
            }
        }
    }

    // ---- orchestrator -------------------------------------------------------------------

    fn orchestrator(&mut self, draft: &OrchestratorDraft) -> Option<Orchestrator> {
        let mode = match draft.mode.as_deref() {
            None | Some("local") => Some(OrchestratorMode::Local),
            Some("remote") => Some(OrchestratorMode::Remote),
            Some(other) => {
                self.issue(
                    "orchestrator.mode",
                    format!(
                        "unknown orchestrator mode {} (use 'local' or 'remote')",
                        quote(other)
                    ),
                );
                None
            }
        }?;
        match mode {
            OrchestratorMode::Local => {
                if draft.url.is_some() {
                    self.issue(
                        "orchestrator.url",
                        "only a remote orchestrator has a url; set mode: remote or remove it",
                    );
                    return None;
                }
                let runtime = self.local_runtime(draft)?;
                Some(Orchestrator {
                    mode,
                    url: None,
                    runtime,
                })
            }
            OrchestratorMode::Remote => {
                if draft.runtime.is_some() {
                    self.issue(
                        "orchestrator.runtime",
                        "the runtime settings are for local mode; a runtime of a remote orchestrator is started with 'fogon runtime serve'",
                    );
                    return None;
                }
                let Some(raw) = draft.url.as_deref() else {
                    self.issue(
                        "orchestrator.url",
                        "a remote orchestrator needs its url (the token comes from 'fogon login')",
                    );
                    return None;
                };
                let url = self.substituted("orchestrator.url", raw)?;
                if !(url.starts_with("https://") || is_loopback_http(&url)) {
                    self.issue(
                        "orchestrator.url",
                        "must start with https:// (http:// only for localhost)",
                    );
                    return None;
                }
                Some(Orchestrator {
                    mode,
                    url: Some(url),
                    runtime: LocalRuntime::default(),
                })
            }
        }
    }

    fn local_runtime(&mut self, draft: &OrchestratorDraft) -> Option<LocalRuntime> {
        let Some(raw) = &draft.runtime else {
            return Some(LocalRuntime::default());
        };
        let mut runtime = LocalRuntime::default();
        let before = self.issues.len();
        if let Some(launcher) = raw.launcher.as_deref() {
            match LauncherKind::parse(launcher) {
                Some(kind) => runtime.launcher = kind,
                None => self.issue(
                    "orchestrator.runtime.launcher",
                    format!("unknown launcher {} (use 'sbx' or 'host')", quote(launcher)),
                ),
            }
        }
        if let Some(count) = raw.max_concurrent {
            match u32::try_from(count) {
                Ok(count) if (1..=MAX_CONCURRENT_LIMIT).contains(&count) => {
                    runtime.max_concurrent = count;
                }
                _ => self.issue(
                    "orchestrator.runtime.max_concurrent",
                    format!("must be between 1 and {MAX_CONCURRENT_LIMIT}"),
                ),
            }
        }
        (self.issues.len() == before).then_some(runtime)
    }

    /// Resolves the references of a template. `None` (and issues) when it cannot be.
    fn resolve(&mut self, path: &str, pieces: &[Piece]) -> Option<String> {
        let before = self.issues.len();
        let mut out = String::new();
        for piece in pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Var(name) if !substitution::in_namespace(name) => self.issue(
                    path,
                    format!("variable {name} is outside the allowed namespace (FOGON_*)"),
                ),
                Piece::Var(name) => match self.env.var(name).filter(|v| !v.trim().is_empty()) {
                    Some(value) => out.push_str(&value),
                    None => self.issue(path, format!("environment variable {name} is not set")),
                },
            }
        }
        (self.issues.len() == before).then_some(out)
    }

    fn template(&mut self, path: &str, raw: &str) -> Option<Vec<Piece>> {
        match substitution::parse(raw) {
            Ok(pieces) => Some(pieces),
            Err(TemplateError::Unterminated) => {
                self.issue(
                    path,
                    "malformed environment variable reference: missing '}'",
                );
                None
            }
            Err(TemplateError::BadName) => {
                self.issue(
                    path,
                    "malformed environment variable reference: a name uses A-Z, 0-9 and '_'",
                );
                None
            }
        }
    }

    /// A value with optional references, not empty once resolved.
    fn substituted(&mut self, path: &str, raw: &str) -> Option<String> {
        let pieces = self.template(path, raw)?;
        let value = self.resolve(path, &pieces)?;
        if value.trim().is_empty() {
            self.issue(path, "must not be empty");
            return None;
        }
        Some(value)
    }

    // ---- lists ----------------------------------------------------------------------------

    /// The providers and, at the same positions, how each is billed.
    fn providers(&mut self, draft: &FactoryDraft) -> (Vec<Provider>, Vec<Billing>) {
        let mut out: Vec<Provider> = Vec::new();
        let mut billing = Vec::new();
        for (index, id) in draft.providers.iter().enumerate() {
            let path = format!("providers[{index}]");
            if !self.plain(&path, id) {
                continue;
            }
            let billed = match draft.provider_billing.get(index).and_then(Option::as_deref) {
                None => Billing::Api,
                Some(text) => Billing::parse(text).unwrap_or_else(|| {
                    self.issue(
                        &format!("{path}.billing"),
                        format!("unknown billing {} (known: api, subscription)", quote(text)),
                    );
                    Billing::Api
                }),
            };
            match Provider::parse(id) {
                None => self.issue(
                    &path,
                    format!("unknown provider {} (known: {PROVIDERS})", quote(id)),
                ),
                Some(provider) if out.contains(&provider) => {
                    self.issue(&path, format!("duplicate provider '{}'", provider.id()));
                }
                Some(provider) => {
                    out.push(provider);
                    billing.push(billed);
                }
            }
        }
        (out, billing)
    }

    fn pricing(&mut self, raw: &[PriceDraft]) -> Vec<(String, Price)> {
        let mut out: Vec<(String, Price)> = Vec::new();
        for entry in raw {
            let model = &entry.model;
            let path = format!("pricing.{}", quote(model));
            let valid_id = !model.is_empty()
                && model.chars().count() <= 128
                && !model.chars().any(|c| c.is_control() || c.is_whitespace());
            if !valid_id {
                self.issue(
                    "pricing",
                    format!(
                        "model id {} must be 1-128 characters without spaces or control characters",
                        quote(model)
                    ),
                );
                continue;
            }
            let mut parts = [0u64; 4];
            let mut ok = true;
            let keys = [
                ("input", &entry.input),
                ("output", &entry.output),
                ("cache_read", &entry.cache_read),
                ("cache_write", &entry.cache_write),
            ];
            for (slot, (key, text)) in parts.iter_mut().zip(keys) {
                let at = format!("{path}.{key}");
                match text.as_deref().map(parse_micro_usd) {
                    None => {
                        self.issue(&at, "is required");
                        ok = false;
                    }
                    Some(Ok(micros)) => *slot = micros,
                    Some(Err(error)) => {
                        self.issue(&at, error.to_string());
                        ok = false;
                    }
                }
            }
            if ok {
                out.push((
                    model.clone(),
                    Price {
                        input: parts[0],
                        output: parts[1],
                        cache_read: parts[2],
                        cache_write: parts[3],
                    },
                ));
            }
        }
        out
    }

    fn repo_url(&mut self, path: &str, raw: &str) -> bool {
        match check_repo_url(raw) {
            Ok(()) => true,
            Err(reason) => {
                self.issue(path, format!("invalid repository URL: {reason}"));
                false
            }
        }
    }

    fn memory_repo(&mut self, raw: Option<&str>) -> Option<String> {
        const PATH: &str = "memory.repo";
        let raw = raw?;
        (self.plain(PATH, raw) && self.repo_url(PATH, raw)).then(|| raw.to_owned())
    }

    /// `stack_commands`: each entry is one valid command name (the rules of `--stack-commands`).
    fn stack_commands(&mut self, raw: Option<&[String]>) -> StackCommands {
        let mut names: Vec<String> = Vec::new();
        for (index, item) in raw.unwrap_or_default().iter().enumerate() {
            let path = format!("stack_commands[{index}]");
            if !self.plain(&path, item) {
                continue;
            }
            match StackCommands::parse(item) {
                Ok(parsed) if !item.contains(',') && parsed.names().len() == 1 => {
                    if !names.contains(item) {
                        names.push(item.clone());
                    }
                }
                Ok(_) => self.issue(&path, format!("{} is not one command name", quote(item))),
                Err(error) => {
                    let reason = match error {
                        StackCommandsError::Invalid(_) => "is not a valid command name",
                        StackCommandsError::NotAllowed(_) => "may never be granted to an agent",
                    };
                    self.issue(&path, format!("{} {reason}", quote(item)));
                }
            }
        }
        StackCommands::new(names)
    }

    /// The `allow` map: a valid project name and a valid list each. Repeats of a project merge.
    fn project_allow(&mut self, raw: &[ProjectAllowDraft]) -> Vec<(Name, Vec<AllowRule>)> {
        let mut out: Vec<(Name, Vec<AllowRule>)> = Vec::new();
        for (index, entry) in raw.iter().enumerate() {
            let name = self.name(&format!("allow[{index}].project"), &entry.project);
            let rules = self.allow(&format!("allow[{index}].rules"), &entry.rules);
            let (Some(name), Some(rules)) = (name, rules) else {
                continue;
            };
            match out.iter_mut().find(|(existing, _)| *existing == name) {
                Some((_, known)) => {
                    for rule in rules {
                        if !known.contains(&rule) {
                            known.push(rule);
                        }
                    }
                }
                None => out.push((name, rules)),
            }
        }
        out
    }

    /// The shape of an `allow` list: each entry has a `command` (a program name). What may never be
    /// allowed is checked at install time, where every entry is re-checked against the shared lists
    /// (CISO F2). Repeats are dropped.
    fn allow(&mut self, path: &str, raw: &[AllowDraft]) -> Option<Vec<AllowRule>> {
        let mut rules: Vec<AllowRule> = Vec::new();
        let mut valid = true;
        for (index, entry) in raw.iter().enumerate() {
            let at = format!("{path}[{index}]");
            let rule = match &entry.command {
                Some(program) if is_program_name(program) => AllowRule::Command(program.clone()),
                Some(program) => {
                    self.issue(
                        &format!("{at}.command"),
                        format!("{} is not a program name", quote(program)),
                    );
                    valid = false;
                    continue;
                }
                None => {
                    self.issue(&at, "an allow entry needs a command");
                    valid = false;
                    continue;
                }
            };
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
        valid.then_some(rules)
    }

    fn agent_provider(
        &mut self,
        path: &str,
        raw: &str,
        providers: &[Provider],
    ) -> Option<Provider> {
        if !self.plain(path, raw) {
            return None;
        }
        let Some(provider) = Provider::parse(raw) else {
            self.issue(
                path,
                format!("unknown provider {} (known: {PROVIDERS})", quote(raw)),
            );
            return None;
        };
        if !providers.contains(&provider) {
            self.issue(path, format!("provider '{raw}' is not listed in providers"));
            return None;
        }
        Some(provider)
    }

    /// The runtime a profile pins, by name; none when it runs on any runtime that has its provider.
    fn agent_runtime(&mut self, path: &str, raw: Option<&str>) -> Result<Name, ()> {
        self.name(path, raw.unwrap_or("local")).ok_or(())
    }

    fn agent_profiles(
        &mut self,
        raw: &[AgentProfileDraft],
        providers: &[Provider],
    ) -> Vec<AgentProfile> {
        let mut out: Vec<AgentProfile> = Vec::new();
        for (index, profile) in raw.iter().enumerate() {
            let at = |field: &str| format!("agent_profiles[{index}].{field}");
            let name = self.name(&at("name"), &profile.name);
            let provider = self.agent_provider(&at("provider"), &profile.provider, providers);
            let runtime = self.agent_runtime(&at("runtime"), profile.runtime.as_deref());
            let model_ok = self.model_ok(&at("model"), profile.model.as_deref());
            let effort = self.effort(&at("effort"), profile.effort.as_deref());
            let harness = self.harness(&at("harness"), profile.harness.as_deref());
            let limits = self.limits(&at("limits"), profile.limits.as_ref());
            let pace = self.pace(&at("pace"), profile.pace.as_deref());
            let (
                Some(name),
                Some(provider),
                Ok(runtime),
                true,
                Ok(effort),
                Ok(harness),
                Ok(limits),
                Some(pace),
            ) = (
                name, provider, runtime, model_ok, effort, harness, limits, pace,
            )
            else {
                continue;
            };
            if out.iter().any(|existing| existing.name == name) {
                self.issue(
                    &at("name"),
                    format!("duplicate agent profile name '{name}'"),
                );
                continue;
            }
            let model = profile
                .model
                .as_deref()
                .map(|model| model.trim().to_owned());
            let harness =
                harness.unwrap_or_else(|| HarnessProfile::default_for(provider, model.as_deref()));
            out.push(AgentProfile {
                name,
                provider,
                runtime,
                model,
                effort,
                harness,
                limits,
                pace,
            });
        }
        out
    }

    /// `Ok(None)` when absent, `Ok(Some(limits))` when valid, `Err` (with an issue) otherwise.
    fn limits(&mut self, path: &str, raw: Option<&LimitsDraft>) -> Result<Option<Limits>, ()> {
        let Some(raw) = raw else { return Ok(None) };
        if raw.tokens.is_none() && raw.minutes.is_none() {
            self.issue(
                path,
                "limits needs `tokens` (a budget per task run) or `minutes` (a deadline per run); remove it to set no limits",
            );
            return Err(());
        }
        let tokens = self.limit(
            &format!("{path}.tokens"),
            raw.tokens,
            (MIN_LIMIT_TOKENS, MAX_LIMIT_TOKENS),
            "a budget this small is used up in a handful of calls (the meter counts every message, cache reads included) and makes the agent stop early and write hand-off notes nobody reads; leave it out to set no limit",
        );
        let minutes = self.limit(
            &format!("{path}.minutes"),
            raw.minutes,
            (MIN_LIMIT_MINUTES, MAX_LIMIT_MINUTES),
            "a deadline this short makes the agent stop early and write hand-off notes nobody reads; leave it out to set no limit",
        );
        match (tokens, minutes) {
            (Ok(tokens), Ok(minutes)) => Ok(Some(Limits { tokens, minutes })),
            _ => Err(()),
        }
    }

    fn limit(
        &mut self,
        path: &str,
        raw: Option<i64>,
        (min, max): (u64, u64),
        why_not_smaller: &str,
    ) -> Result<Option<u64>, ()> {
        let Some(raw) = raw else { return Ok(None) };
        match u64::try_from(raw) {
            Ok(value) if value < min => {
                self.issue(
                    path,
                    format!("{value} is too small: {why_not_smaller}. Use at least {min}"),
                );
                Err(())
            }
            Ok(value) if value > max => {
                self.issue(
                    path,
                    format!("{value} is too large: the most it accepts is {max}"),
                );
                Err(())
            }
            Ok(value) => Ok(Some(value)),
            Err(_) => {
                self.issue(path, format!("{raw} is not a positive number"));
                Err(())
            }
        }
    }

    fn pace(&mut self, path: &str, raw: Option<&str>) -> Option<Pace> {
        let Some(text) = raw else {
            return Some(Pace::default());
        };
        if !self.plain(path, text) {
            return None;
        }
        let pace = Pace::parse(text);
        if pace.is_none() {
            self.issue(
                path,
                format!("{} is not one of: use_budget, finish_fast", quote(text)),
            );
        }
        pace
    }

    fn model_ok(&mut self, path: &str, raw: Option<&str>) -> bool {
        let Some(text) = raw else { return true };
        if !self.plain(path, text) {
            return false;
        }
        let trimmed = text.trim();
        let valid = !trimmed.is_empty()
            && trimmed.chars().count() <= MAX_MODEL
            && trimmed.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/' | '[' | ']')
            });
        if !valid {
            self.issue(
                path,
                format!(
                    "{} is not a model id (letters, digits and - _ . : / [ ], at most {MAX_MODEL} characters)",
                    quote(text)
                ),
            );
        }
        valid
    }

    /// `Ok(None)` when absent, `Ok(Some(level))` when valid, `Err` (with an issue) otherwise.
    fn effort(&mut self, path: &str, raw: Option<&str>) -> Result<Option<Level>, ()> {
        let Some(text) = raw else { return Ok(None) };
        if !self.plain(path, text) {
            return Err(());
        }
        let level = Level::parse(text);
        if level.is_none() {
            self.issue(
                path,
                format!("{} is not one of: low, medium, high", quote(text)),
            );
        }
        level.map(Some).ok_or(())
    }

    /// `Ok(None)` when absent (the default rule decides once provider and model are known),
    /// `Ok(Some(profile))` when valid, `Err` (with an issue) otherwise.
    fn harness(&mut self, path: &str, raw: Option<&str>) -> Result<Option<HarnessProfile>, ()> {
        let Some(text) = raw else {
            return Ok(None);
        };
        if !self.plain(path, text) {
            return Err(());
        }
        let harness = HarnessProfile::parse(text);
        if harness.is_none() {
            self.issue(path, format!("{} is not one of: lean, guided", quote(text)));
        }
        harness.map(Some).ok_or(())
    }

    /// The profile a project names, or the factory's only profile when it names none; `Err` has
    /// an issue.
    fn agent_profile(
        &mut self,
        index: usize,
        project: &ProjectDraft,
        profiles: &[AgentProfile],
    ) -> Result<Name, ()> {
        let path = format!("projects[{index}].agent_profile");
        let known = || {
            if profiles.is_empty() {
                "none".to_owned()
            } else {
                profiles
                    .iter()
                    .map(|profile| profile.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        };
        let Some(raw) = project.agent_profile.as_deref() else {
            if let [only] = profiles {
                return Ok(only.name.clone());
            }
            self.issue(
                &path,
                format!(
                    "a project names the agent profile of its agent (declared: {})",
                    known()
                ),
            );
            return Err(());
        };
        if !self.plain(&path, raw) {
            return Err(());
        }
        if let Some(profile) = profiles.iter().find(|profile| profile.name.as_str() == raw) {
            return Ok(profile.name.clone());
        }
        self.issue(
            &path,
            format!(
                "unknown agent profile {} (declared: {})",
                quote(raw),
                known()
            ),
        );
        Err(())
    }

    fn done_criteria(&mut self, index: usize, project: &ProjectDraft) -> Option<Vec<String>> {
        let path = format!("projects[{index}].done_criteria");
        if project.done_criteria.len() > MAX_DONE_CRITERIA {
            self.issue(
                &path,
                format!(
                    "at most {MAX_DONE_CRITERIA} criteria, got {}",
                    project.done_criteria.len()
                ),
            );
            return None;
        }
        let mut out = Vec::new();
        let before = self.issues.len();
        for (position, criterion) in project.done_criteria.iter().enumerate() {
            let at = format!("{path}[{position}]");
            if !self.plain(&at, criterion) {
                continue;
            }
            let text = criterion.trim();
            if text.is_empty() || text.chars().count() > MAX_CRITERION {
                self.issue(
                    &at,
                    format!("a criterion has 1 to {MAX_CRITERION} characters"),
                );
            } else if text.chars().any(char::is_control) {
                self.issue(&at, "a criterion cannot have control characters");
            } else {
                out.push(text.to_owned());
            }
        }
        (self.issues.len() == before).then_some(out)
    }

    fn projects(
        &mut self,
        raw: &[ProjectDraft],
        profiles: &[AgentProfile],
    ) -> (Vec<Project>, Vec<(Name, String)>) {
        let mut out: Vec<Project> = Vec::new();
        let mut prefixes: Vec<(Name, String)> = Vec::new();
        for (index, project) in raw.iter().enumerate() {
            let name_path = format!("projects[{index}].name");
            let name = self.name(&name_path, &project.name);
            let repos = self.repos(index, project);
            let agent_profile = self.agent_profile(index, project, profiles);
            let done_criteria = self.done_criteria(index, project);
            let base_branch = self.base_branch(index, project);
            let key_prefix = self.key_prefix(index, project);
            let (
                Some(name),
                Some(repos),
                Ok(agent_profile),
                Some(done_criteria),
                Some(base_branch),
                Ok(key_prefix),
            ) = (
                name,
                repos,
                agent_profile,
                done_criteria,
                base_branch,
                key_prefix,
            )
            else {
                continue;
            };
            if let Some(prefix) = &key_prefix
                && prefixes.iter().any(|(_, other)| other == prefix)
            {
                self.issue(
                    &format!("projects[{index}].key_prefix"),
                    format!("duplicate key prefix '{prefix}'"),
                );
                continue;
            }
            if out.iter().any(|existing| existing.name == name) {
                self.issue(&name_path, format!("duplicate project name '{name}'"));
                continue;
            }
            if let Some(prefix) = key_prefix {
                prefixes.push((name.clone(), prefix));
            }
            out.push(Project {
                name,
                repos,
                agent_profile,
                done_criteria,
                base_branch,
            });
        }
        (out, prefixes)
    }

    /// The ticket-key prefix of a project: 2 to 6 characters of `A-Z0-9`, or absent (derived).
    fn key_prefix(&mut self, index: usize, project: &ProjectDraft) -> Result<Option<String>, ()> {
        let path = format!("projects[{index}].key_prefix");
        let Some(raw) = project.key_prefix.as_deref() else {
            return Ok(None);
        };
        if !self.plain(&path, raw) {
            return Err(());
        }
        let valid = (2..=6).contains(&raw.len())
            && raw
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        if valid {
            Ok(Some(raw.to_owned()))
        } else {
            self.issue(
                &path,
                format!(
                    "{} is not a key prefix: use 2 to 6 characters of A-Z and 0-9",
                    quote(raw)
                ),
            );
            Err(())
        }
    }

    fn base_branch(&mut self, index: usize, project: &ProjectDraft) -> Option<String> {
        let path = format!("projects[{index}].base_branch");
        let Some(raw) = project.base_branch.as_deref() else {
            return Some("develop".to_owned());
        };
        if !self.plain(&path, raw) {
            return None;
        }
        if !valid_branch(raw) {
            self.issue(&path, format!("{} is not a valid branch name", quote(raw)));
            return None;
        }
        Some(raw.to_owned())
    }

    fn repos(&mut self, index: usize, project: &ProjectDraft) -> Option<Vec<Repo>> {
        let path = format!("projects[{index}].repos");
        if project.repos.is_empty() {
            self.issue(&path, "at least one repo is required");
            return None;
        }
        let before = self.issues.len();
        let mut repos: Vec<Repo> = Vec::new();
        for (position, raw) in project.repos.iter().enumerate() {
            let url_path = format!("{path}[{position}].url");
            if !self.plain(&url_path, &raw.url) {
                continue;
            }
            if raw.url.trim().is_empty() {
                self.issue(&url_path, "must not be empty");
            } else if !self.repo_url(&url_path, &raw.url) {
                // reported
            } else if repos.iter().any(|repo| repo.url == raw.url) {
                self.issue(&url_path, format!("duplicate repo url {}", quote(&raw.url)));
            } else {
                repos.push(Repo {
                    url: raw.url.clone(),
                    home: raw.home.unwrap_or(false),
                });
            }
        }
        let homes = project
            .repos
            .iter()
            .filter(|repo| repo.home == Some(true))
            .count();
        if homes != 1 {
            self.issue(
                &path,
                format!("exactly one repo must have `home: true`, found {homes}"),
            );
        }
        (self.issues.len() == before).then_some(repos)
    }

    fn human(&mut self, language: Option<String>) -> Option<Human> {
        let Some(raw) = language else {
            return Some(Human::default());
        };
        if !self.plain("human.language", &raw) {
            return None;
        }
        let tag = LanguageTag::parse(&raw);
        if tag.is_none() {
            self.issue(
                "human.language",
                format!(
                    "{} is not a language tag such as 'es' or 'es-AR'",
                    quote(&raw)
                ),
            );
        }
        tag.map(|language| Human { language })
    }
}

/// Whether `url` is plain `http://` to this machine: `localhost`, `127.x.y.z` or `[::1]`, with an
/// optional port and path. Anything else must use https, so the token never crosses the network
/// in the clear.
fn is_loopback_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = match authority.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    host.eq_ignore_ascii_case("localhost")
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}
