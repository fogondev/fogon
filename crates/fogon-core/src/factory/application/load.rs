use std::collections::HashMap;
use std::fmt;

use super::ports::{Environment, FactorySource, FactorySourceError};
use super::substitution::{self, Piece, TemplateError};
use crate::factory::domain::{
    Agent, AgentDraft, AgentProfile, AgentProfileDraft, AllowDraft, AllowRule, Billing, Factory,
    FactoryDraft, HarnessProfile, Human, IntegrationGate, LanguageTag, Level, Orchestrator,
    OrchestratorDraft, OrchestratorKind, Price, PriceDraft, Project, ProjectDraft, Provider, Repo,
    Role, Runtime, RuntimeKind, StackCommands, StackCommandsError, TokenSource, parse_micro_usd,
};
use crate::shared::domain::{
    InvalidName, Name, Secret, check_repo_url, is_multica_words, is_program_name, quote,
    valid_branch,
};

/// Most characters of an agent's personality.
const MAX_PERSONALITY: usize = 1000;

const PROVIDERS: &str = "claude-code, codex, gemini";
const ROLES: &str = "chief-of-staff, architect, developer, devops, ciso, qa, ci-gate";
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
    let runtimes = v.runtimes(&draft);
    let runtime_names: Vec<&str> = draft
        .runtimes
        .iter()
        .map(|runtime| runtime.name.as_str())
        .collect();
    let agents = v.agents(&draft, &providers, &runtime_names);
    let declared: Vec<&str> = draft
        .agents
        .iter()
        .map(|agent| agent.name.as_str())
        .collect();
    let agent_profiles = v.agent_profiles(&draft.agent_profiles, &providers, &runtime_names);
    let projects = v.projects(&draft.projects, &declared, &agents, &agent_profiles);
    let human = v.human(draft.human.and_then(|human| human.language));
    let memory_repo = v.memory_repo(draft.memory_repo.as_deref());
    let stack_commands = v.stack_commands(draft.stack_commands.as_deref());
    let routing = v.routing(draft.routing.as_deref());
    match (orchestrator, human) {
        (Some(orchestrator), Some(human)) if v.issues.is_empty() => Ok(Factory {
            orchestrator,
            providers,
            billing,
            pricing,
            runtimes,
            agents,
            agent_profiles,
            projects,
            human,
            memory_repo,
            attribution: draft.attribution.unwrap_or(true),
            stack_commands,
            telemetry: draft.telemetry,
            routing,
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
                "environment variable references are only allowed in orchestrator.url, orchestrator.token and orchestrator.workspace",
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
        let kind = if draft.kind == "multica" {
            Some(OrchestratorKind::Multica)
        } else {
            self.issue(
                "orchestrator.type",
                format!(
                    "unknown orchestrator type {} (only 'multica' is supported)",
                    quote(&draft.kind)
                ),
            );
            None
        };
        let url = self.substituted("orchestrator.url", &draft.url);
        let token = self.token(draft.token.as_deref());
        let workspace = self.substituted("orchestrator.workspace", &draft.workspace);
        Some(Orchestrator {
            kind: kind?,
            url: url?,
            token: token?,
            workspace: workspace?,
        })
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
                    format!(
                        "variable {name} is outside the allowed namespace (MULTICA_*, FOGON_*)"
                    ),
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

    /// The token: absent (the keychain) or exactly one reference, nothing else. A literal is
    /// never accepted nor echoed.
    fn token(&mut self, raw: Option<&str>) -> Option<TokenSource> {
        const PATH: &str = "orchestrator.token";
        let Some(raw) = raw else {
            return Some(TokenSource::CredentialStore);
        };
        let pieces = self.template(PATH, raw)?;
        let [Piece::Var(variable)] = pieces.as_slice() else {
            self.issue(
                PATH,
                "must be exactly one environment variable reference such as ${MULTICA_API_TOKEN}; secrets never live in the file",
            );
            return None;
        };
        let variable = variable.clone();
        self.resolve(PATH, &pieces)
            .map(|value| TokenSource::Environment {
                variable,
                secret: Secret::new(value),
            })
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

    fn runtimes(&mut self, draft: &FactoryDraft) -> Vec<Runtime> {
        let mut out: Vec<Runtime> = Vec::new();
        for (index, raw) in draft.runtimes.iter().enumerate() {
            let name = self.name(&format!("runtimes[{index}].name"), &raw.name);
            let type_path = format!("runtimes[{index}].type");
            let kind = match raw.kind.as_deref() {
                None | Some("host") => Some(RuntimeKind::Host),
                Some(other) => {
                    if self.plain(&type_path, other) {
                        self.issue(
                            &type_path,
                            format!(
                                "unknown runtime type {} (only 'host' is supported)",
                                quote(other)
                            ),
                        );
                    }
                    None
                }
            };
            let machine_ok = self.machine_ok(
                &format!("runtimes[{index}].machine"),
                raw.machine.as_deref(),
            );
            let Some(name) = name else { continue };
            if out.iter().any(|runtime| runtime.name == name) {
                self.issue(
                    &format!("runtimes[{index}].name"),
                    format!("duplicate runtime name '{name}'"),
                );
                continue;
            }
            if let (Some(kind), true) = (kind, machine_ok) {
                out.push(Runtime {
                    name,
                    kind,
                    machine: raw.machine.clone(),
                });
            }
        }
        out
    }

    /// Whether the machine (when present) is valid; reports why not.
    fn machine_ok(&mut self, path: &str, raw: Option<&str>) -> bool {
        let Some(raw) = raw else { return true };
        if !self.plain(path, raw) {
            return false;
        }
        let valid = (1..=63).contains(&raw.len())
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if !valid {
            self.issue(
                path,
                "must have 1 to 63 characters: ASCII letters, digits, '.', '-' and '_'",
            );
        }
        valid
    }

    /// Whether the display name (when present) is valid; reports why not.
    fn display_name_ok(&mut self, path: &str, raw: Option<&str>) -> bool {
        let Some(raw) = raw else { return true };
        if !self.plain(path, raw) {
            return false;
        }
        let trimmed = raw.trim();
        let valid = !trimmed.is_empty()
            && trimmed.chars().count() <= 64
            && !trimmed.chars().any(char::is_control);
        if !valid {
            self.issue(
                path,
                "must have 1 to 64 characters after trimming, without control characters",
            );
        }
        valid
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

    /// `routing`: `on` or `off`; absent means `on`.
    fn routing(&mut self, raw: Option<&str>) -> bool {
        match raw {
            None | Some("on") => true,
            Some("off") => false,
            Some(other) => {
                self.issue("routing", format!("{} is not on or off", quote(other)));
                true
            }
        }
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
                        StackCommandsError::NotAllowed(_) => "may never be granted to a role",
                    };
                    self.issue(&path, format!("{} {reason}", quote(item)));
                }
            }
        }
        StackCommands::new(names)
    }

    fn level(&mut self, path: &str, raw: Option<&str>) -> Option<Level> {
        let Some(raw) = raw else {
            return Some(Level::default());
        };
        if !self.plain(path, raw) {
            return None;
        }
        let level = Level::parse(raw);
        if level.is_none() {
            self.issue(
                path,
                format!("{} is not one of low, medium, high", quote(raw)),
            );
        }
        level
    }

    fn agents(
        &mut self,
        draft: &FactoryDraft,
        providers: &[Provider],
        runtimes: &[&str],
    ) -> Vec<Agent> {
        let mut out: Vec<Agent> = Vec::new();
        let mut seen: HashMap<Name, usize> = HashMap::new();
        for (index, raw) in draft.agents.iter().enumerate() {
            if let Some(agent) = self.agent(index, raw, providers, runtimes) {
                if let Some(first) = seen.get(&agent.name) {
                    self.issue(
                        &format!("agents[{index}].name"),
                        format!(
                            "duplicate agent name '{}' (also agents[{first}])",
                            agent.name
                        ),
                    );
                } else {
                    seen.insert(agent.name.clone(), index);
                    out.push(agent);
                }
            }
        }
        out
    }

    fn agent(
        &mut self,
        index: usize,
        raw: &AgentDraft,
        providers: &[Provider],
        runtimes: &[&str],
    ) -> Option<Agent> {
        let at = |field: &str| format!("agents[{index}].{field}");
        let name = self.name(&at("name"), &raw.name);
        let display_name_ok =
            self.display_name_ok(&at("display_name"), raw.display_name.as_deref());
        let role = self.role(&at("role"), &raw.role);
        let provider = self.agent_provider(&at("provider"), &raw.provider, providers);
        if role == Some(Role::CiGate) && provider.is_some_and(|p| p != Provider::ClaudeCode) {
            self.issue(
                &at("provider"),
                "the ci-gate role needs the claude-code provider (its hook is a Claude Code hook)",
            );
            return None;
        }
        let runtime = self.agent_runtime(&at("runtime"), &raw.runtime, runtimes);
        let personality_ok = self.personality_ok(&at("personality"), raw.personality.as_deref());
        let autonomy = self.level(&at("autonomy"), raw.autonomy.as_deref());
        let verbosity = self.level(&at("verbosity"), raw.verbosity.as_deref());
        let strictness = self.level(&at("strictness"), raw.strictness.as_deref());
        let allow = self.allow(&at("allow"), &raw.allow);
        Some(Agent {
            name: name?,
            display_name: display_name_ok.then(|| {
                raw.display_name
                    .as_deref()
                    .map(|text| text.trim().to_owned())
            })?,
            role: role?,
            provider: provider?,
            runtime: runtime?,
            personality: personality_ok.then(|| raw.personality.clone()).flatten(),
            autonomy: autonomy?,
            verbosity: verbosity?,
            strictness: strictness?,
            allow: allow?,
        })
    }

    /// The shape of an `allow` list: each entry has exactly one of `command` (a program name) or
    /// `multica` (one to three words). What may never be allowed is checked at install time, where
    /// every entry is re-checked against the shared lists (CISO F2). Repeats are dropped.
    fn allow(&mut self, path: &str, raw: &[AllowDraft]) -> Option<Vec<AllowRule>> {
        let mut rules: Vec<AllowRule> = Vec::new();
        let mut valid = true;
        for (index, entry) in raw.iter().enumerate() {
            let at = format!("{path}[{index}]");
            let rule = match (&entry.command, &entry.multica) {
                (Some(program), None) if is_program_name(program) => {
                    AllowRule::Command(program.clone())
                }
                (Some(program), None) => {
                    self.issue(
                        &format!("{at}.command"),
                        format!("{} is not a program name", quote(program)),
                    );
                    valid = false;
                    continue;
                }
                (None, Some(words)) if is_multica_words(words) => AllowRule::Multica(words.clone()),
                (None, Some(words)) => {
                    self.issue(
                        &format!("{at}.multica"),
                        format!("{} is not one to three multica words", quote(words)),
                    );
                    valid = false;
                    continue;
                }
                _ => {
                    self.issue(&at, "an allow entry has exactly one of command or multica");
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

    fn role(&mut self, path: &str, raw: &str) -> Option<Role> {
        if !self.plain(path, raw) {
            return None;
        }
        let role = Role::parse(raw);
        if role.is_none() {
            self.issue(
                path,
                format!("unknown role {} (known: {ROLES})", quote(raw)),
            );
        }
        role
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

    /// `runtimes` are the names declared in the file, valid or not: a broken runtime entry is
    /// reported once under `runtimes`, not again for every agent that uses it.
    fn agent_runtime(&mut self, path: &str, raw: &str, runtimes: &[&str]) -> Option<Name> {
        if !self.plain(path, raw) {
            return None;
        }
        if runtimes.contains(&raw) {
            // An invalid declared name was already reported under `runtimes`.
            return raw.parse::<Name>().ok();
        }
        let valid: Vec<&str> = runtimes
            .iter()
            .copied()
            .filter(|name| name.parse::<Name>().is_ok())
            .collect();
        let declared = if valid.is_empty() {
            "none".to_owned()
        } else {
            valid.join(", ")
        };
        self.issue(
            path,
            format!(
                "unknown runtime {} (declared runtimes: {declared})",
                quote(raw)
            ),
        );
        None
    }

    /// Whether the personality (when present) is acceptable; reports why not.
    fn personality_ok(&mut self, path: &str, raw: Option<&str>) -> bool {
        let Some(text) = raw else { return true };
        if !self.plain(path, text) {
            return false;
        }
        let len = text.chars().count();
        if len > MAX_PERSONALITY {
            self.issue(
                path,
                format!("at most {MAX_PERSONALITY} characters, got {len}"),
            );
            return false;
        }
        true
    }

    fn agent_profiles(
        &mut self,
        raw: &[AgentProfileDraft],
        providers: &[Provider],
        runtimes: &[&str],
    ) -> Vec<AgentProfile> {
        let mut out: Vec<AgentProfile> = Vec::new();
        for (index, profile) in raw.iter().enumerate() {
            let at = |field: &str| format!("agent_profiles[{index}].{field}");
            let name = self.name(&at("name"), &profile.name);
            let provider = self.agent_provider(&at("provider"), &profile.provider, providers);
            let runtime = self.agent_runtime(&at("runtime"), &profile.runtime, runtimes);
            let model_ok = self.model_ok(&at("model"), profile.model.as_deref());
            let effort = self.effort(&at("effort"), profile.effort.as_deref());
            let harness = self.harness(&at("harness"), profile.harness.as_deref());
            let (Some(name), Some(provider), Some(runtime), true, Ok(effort), Some(harness)) =
                (name, provider, runtime, model_ok, effort, harness)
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
            out.push(AgentProfile {
                name,
                provider,
                runtime,
                model: profile
                    .model
                    .as_deref()
                    .map(|model| model.trim().to_owned()),
                effort,
                harness,
            });
        }
        out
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

    fn harness(&mut self, path: &str, raw: Option<&str>) -> Option<HarnessProfile> {
        let Some(text) = raw else {
            return Some(HarnessProfile::default());
        };
        if !self.plain(path, text) {
            return None;
        }
        let harness = HarnessProfile::parse(text);
        if harness.is_none() {
            self.issue(path, format!("{} is not one of: lean, guided", quote(text)));
        }
        harness
    }

    /// The profile a project names, or the factory's only profile when it names none (and has no
    /// old-brigade team). `Ok(None)` is a project still on the brigade; `Err` has an issue.
    fn agent_profile(
        &mut self,
        index: usize,
        project: &ProjectDraft,
        profiles: &[AgentProfile],
    ) -> Result<Option<Name>, ()> {
        let path = format!("projects[{index}].agent_profile");
        let Some(raw) = project.agent_profile.as_deref() else {
            return Ok(match profiles {
                [only] if project.team.is_empty() => Some(only.name.clone()),
                _ => None,
            });
        };
        if !self.plain(&path, raw) {
            return Err(());
        }
        if !project.team.is_empty() {
            self.issue(
                &format!("projects[{index}].team"),
                "team is replaced by agent_profile (D105): a project has one agent, not a team",
            );
            return Err(());
        }
        if let Some(profile) = profiles.iter().find(|profile| profile.name.as_str() == raw) {
            return Ok(Some(profile.name.clone()));
        }
        let known = if profiles.is_empty() {
            "none".to_owned()
        } else {
            profiles
                .iter()
                .map(|profile| profile.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        self.issue(
            &path,
            format!("unknown agent profile {} (declared: {known})", quote(raw)),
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
        declared: &[&str],
        agents: &[Agent],
        profiles: &[AgentProfile],
    ) -> Vec<Project> {
        let mut out: Vec<Project> = Vec::new();
        for (index, project) in raw.iter().enumerate() {
            let name_path = format!("projects[{index}].name");
            let name = self.name(&name_path, &project.name);
            let repos = self.repos(index, project);
            let agent_profile = self.agent_profile(index, project, profiles);
            let done_criteria = self.done_criteria(index, project);
            let team = self.team(index, project, declared);
            let gate = self.integration_gate(index, project);
            let base_branch = self.base_branch(index, project);
            let (
                Some(name),
                Some(repos),
                Ok(agent_profile),
                Some(done_criteria),
                Some(team),
                Some(integration_gate),
                Some(base_branch),
            ) = (
                name,
                repos,
                agent_profile,
                done_criteria,
                team,
                gate,
                base_branch,
            )
            else {
                continue;
            };
            if agent_profile.is_some() && Role::parse(name.as_str()).is_some() {
                // The project's agent is named after the project, and the install keys its files
                // by that name: a role id would be read as the old role. E4 drops this rule.
                self.issue(
                    &name_path,
                    format!("'{name}' is the id of a role of the old brigade: pick another name"),
                );
                continue;
            }
            let wanted = integration_gate.role();
            // Only when everything else is valid: a dropped agent would be reported twice. A
            // project with its own agent has no gate to staff (D105).
            if agent_profile.is_none()
                && self.issues.is_empty()
                && !team
                    .iter()
                    .any(|member| agents.iter().any(|a| a.name == *member && a.role == wanted))
            {
                self.issue(
                    &format!("projects[{index}].team"),
                    format!(
                        "integration_gate {} needs an agent with role {} on the team",
                        integration_gate.id(),
                        wanted.id()
                    ),
                );
                continue;
            }
            if out.iter().any(|existing| existing.name == name) {
                self.issue(&name_path, format!("duplicate project name '{name}'"));
                continue;
            }
            out.push(Project {
                name,
                repos,
                agent_profile,
                done_criteria,
                team,
                integration_gate,
                base_branch,
            });
        }
        out
    }

    fn integration_gate(
        &mut self,
        index: usize,
        project: &ProjectDraft,
    ) -> Option<IntegrationGate> {
        let path = format!("projects[{index}].integration_gate");
        let Some(raw) = project.integration_gate.as_deref() else {
            return Some(IntegrationGate::default());
        };
        if !self.plain(&path, raw) {
            return None;
        }
        let gate = IntegrationGate::parse(raw);
        if gate.is_none() {
            self.issue(&path, format!("{} is not one of: ci, devops", quote(raw)));
        }
        gate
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

    fn team(&mut self, index: usize, project: &ProjectDraft, agents: &[&str]) -> Option<Vec<Name>> {
        let before = self.issues.len();
        let mut team: Vec<Name> = Vec::new();
        for (position, member) in project.team.iter().enumerate() {
            let path = format!("projects[{index}].team[{position}]");
            if !self.plain(&path, member) {
                continue;
            }
            if !agents.contains(&member.as_str()) {
                self.issue(&path, format!("unknown agent {}", quote(member)));
                continue;
            }
            // A declared agent whose own name is invalid was already reported under `agents`.
            let Ok(name) = member.parse::<Name>() else {
                continue;
            };
            if team.contains(&name) {
                self.issue(&path, format!("duplicate team member '{name}'"));
            } else {
                team.push(name);
            }
        }
        (self.issues.len() == before).then_some(team)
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
