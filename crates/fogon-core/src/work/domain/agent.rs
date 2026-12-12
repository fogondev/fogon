use std::fmt;

use super::error::DomainError;
use super::guardrails::Guardrails;
use super::project::AgentProfile;
use super::workspace::{MAX_NAME_CHARS, WorkspaceName, is_valid_name};

/// The ending of the name an agent takes from its project (`<project>-agent`).
const DERIVED_SUFFIX: &str = "-agent";

/// The name of an agent, unique within its workspace: the same rule as a workspace's (1 to 32
/// characters of `a-z0-9-`, starting with a letter).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentName(String);

impl AgentName {
    /// Checks a name.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] unless it is 1 to 32 characters of `a-z0-9-` that start with a
    /// letter.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        if is_valid_name(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(DomainError::Invalid(format!(
                "invalid agent name: it is 1 to 32 characters of a-z0-9- that start with a letter, got {}",
                crate::shared::domain::quote(text)
            )))
        }
    }

    /// The name of the agent a project gets when it has none (D138): `<project>-agent`, with the
    /// project name made valid by lowercasing it, turning every other character into `-` and
    /// starting it with `p-` when it does not begin with a letter, and cut so the whole name fits
    /// 32 characters. When the workspace already has an agent of that name (`taken`), a counter
    /// follows (`<project>-agent-2`, `-3`, ...); the first free one wins, so the result depends
    /// only on the project name and on what is taken.
    #[must_use]
    pub fn derived_from(project: &str, taken: impl Fn(&str) -> bool) -> Self {
        let mut base: String = project
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        if !base.starts_with(|c: char| c.is_ascii_lowercase()) {
            base.insert_str(0, "p-");
        }
        let mut counter = 1_u32;
        loop {
            let tail = if counter == 1 {
                DERIVED_SUFFIX.to_owned()
            } else {
                format!("{DERIVED_SUFFIX}-{counter}")
            };
            let room = MAX_NAME_CHARS - tail.len();
            let head = base.get(..room.min(base.len())).unwrap_or(&base);
            let candidate = format!("{head}{tail}");
            if !taken(&candidate) {
                return Self(candidate);
            }
            counter += 1;
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How an agent talks (D145): the conversation settings, kept small until the chat needs more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TalkConfig {
    /// Whether the agent can be talked to.
    pub enabled: bool,
}

/// The most characters of a model id.
const MAX_MODEL: usize = 100;

/// The token budget of a conversation when its agent sets none (S9): input plus output tokens of
/// all its turns.
pub const DEFAULT_TALK_BUDGET_TOKENS: u64 = 200_000;

/// What a conversation turn of an agent runs with and may spend (S9, D145): the `talk` model and
/// effort replace the agent's own for turns (each unset falls back to the profile's), and the
/// budget caps what a whole conversation spends. It lives apart from [`TalkConfig`] so a
/// declarative file that carries only `enabled` leaves it as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TalkSettings {
    /// The model of the turns; the agent's own when absent.
    pub model: Option<String>,
    /// The reasoning effort of the turns (`low`, `medium`, `high`); the agent's own when absent.
    pub effort: Option<String>,
    /// The tokens (input plus output) a conversation may spend over all its turns;
    /// [`DEFAULT_TALK_BUDGET_TOKENS`] when absent.
    pub budget_tokens: Option<u64>,
}

impl TalkSettings {
    /// The budget of a conversation of the agent.
    #[must_use]
    pub fn budget(&self) -> u64 {
        self.budget_tokens.unwrap_or(DEFAULT_TALK_BUDGET_TOKENS)
    }

    /// Checks what a store must not keep: a model id of letters, digits and `- _ . : / [ ]`, an
    /// effort of `low`, `medium` or `high` (the rules of the agent's own model and effort in the
    /// configuration file), and a budget of at least one token.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] naming the field.
    pub fn validate(&self) -> Result<(), DomainError> {
        if let Some(model) = &self.model {
            let trimmed = model.trim();
            let valid = !trimmed.is_empty()
                && trimmed == model
                && trimmed.chars().count() <= MAX_MODEL
                && trimmed.chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(c, '-' | '_' | '.' | ':' | '/' | '[' | ']')
                });
            if !valid {
                return Err(DomainError::Invalid(format!(
                    "talk.model {} is not a model id (letters, digits and - _ . : / [ ], at most {MAX_MODEL} characters)",
                    crate::shared::domain::quote(model)
                )));
            }
        }
        if let Some(effort) = &self.effort
            && !matches!(effort.as_str(), "low" | "medium" | "high")
        {
            return Err(DomainError::Invalid(format!(
                "talk.effort {} is not one of: low, medium, high",
                crate::shared::domain::quote(effort)
            )));
        }
        if self.budget_tokens == Some(0) {
            return Err(DomainError::Invalid(
                "talk.budget_tokens must be at least 1 (leave it out for the default)".to_owned(),
            ));
        }
        Ok(())
    }
}

/// An agent of a workspace: who works on the tickets of the projects it is assigned to (D138).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    /// The workspace it belongs to.
    pub workspace: WorkspaceName,
    /// Its name, unique within the workspace.
    pub name: AgentName,
    /// What it is told to be and to do, on top of the provider's own prompt.
    pub instructions: String,
    /// How its runs are made: provider, model, effort, limits, runtime, label.
    pub profile: AgentProfile,
    /// The skills it loads.
    pub skills: Vec<String>,
    /// How many runs of this agent may be active at once; no cap of its own when none.
    pub max_parallel_runs: Option<u32>,
    /// How it talks.
    pub talk: TalkConfig,
    /// The model, effort and budget of its conversations.
    pub talk_settings: TalkSettings,
    /// What the platform enforces around its runs (S8); the project's layer merges with it.
    pub guardrails: Guardrails,
    /// The image its sandboxes start from (`sandbox.image`, T3.7, D153); the machine's image
    /// when absent.
    pub sandbox_image: Option<String>,
    /// The MCP servers it declares besides `fogon`, which is always there (S7, T3.5, D144).
    pub mcp_servers: Vec<super::McpServer>,
    /// How much structure the base prompt `fogon sync` renders for its projects carries
    /// (`lean` or `guided`, T2.4d, D151); none: the one of the legacy profile, else `lean`.
    pub harness: Option<String>,
    /// Where the agent may create tickets from a run (T7.2, D160); none: the default of its level
    /// (see [`CanCreate::default_for`]).
    pub can_create: Option<CanCreate>,
    /// The template it was created from; an edit never changes it.
    pub template: Option<String>,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
    /// When it was last written, Unix milliseconds.
    pub updated_at: i64,
}

impl Agent {
    /// An agent with no instructions, skills or template, created at `now`.
    #[must_use]
    pub fn new(workspace: WorkspaceName, name: AgentName, profile: AgentProfile, now: i64) -> Self {
        Self {
            workspace,
            name,
            instructions: String::new(),
            profile,
            skills: Vec::new(),
            max_parallel_runs: None,
            talk: TalkConfig::default(),
            talk_settings: TalkSettings::default(),
            guardrails: Guardrails::default(),
            sandbox_image: None,
            mcp_servers: Vec::new(),
            harness: None,
            can_create: None,
            template: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Checks what a store must not keep.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] when `max_parallel_runs` is zero: an agent that may never run is
    /// better off deleted, and `None` is how to say no cap; when its talk settings or guardrails
    /// are not valid.
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.max_parallel_runs == Some(0) {
            return Err(DomainError::Invalid(
                "max_parallel_runs must be at least 1 (leave it out for no cap)".to_owned(),
            ));
        }
        self.talk_settings.validate()?;
        if let Some(image) = &self.sandbox_image {
            validate_sandbox_image(image)?;
        }
        super::validate_mcp_servers(&self.mcp_servers)?;
        if let Some(harness) = &self.harness {
            validate_harness(harness)?;
        }
        self.guardrails.validate()
    }
}

/// Where an agent may create tickets from a run (T7.2, D160).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanCreate {
    /// Nowhere.
    None,
    /// Tickets of the projects the agent is assigned to.
    Projects,
    /// Tickets of its workspace and of any of its projects.
    Workspace,
}

impl CanCreate {
    /// The default of a level: an agent assigned to no project is of the whole workspace and
    /// creates in the workspace and its projects; an agent of projects creates nothing.
    #[must_use]
    pub fn default_for(assigned_projects: usize) -> Self {
        if assigned_projects == 0 {
            Self::Workspace
        } else {
            Self::None
        }
    }

    /// The name stored and shown.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Projects => "projects",
            Self::Workspace => "workspace",
        }
    }

    /// Reads a name.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] naming the field and the accepted values.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        match name {
            "none" => Ok(Self::None),
            "projects" => Ok(Self::Projects),
            "workspace" => Ok(Self::Workspace),
            other => Err(DomainError::Invalid(format!(
                "can_create {} is not one of: none, projects, workspace",
                crate::shared::domain::quote(other)
            ))),
        }
    }
}

impl Agent {
    /// Where it may create tickets: what it sets, else the default of its level, given how many
    /// projects it is assigned to.
    #[must_use]
    pub fn creates(&self, assigned_projects: usize) -> CanCreate {
        self.can_create
            .unwrap_or_else(|| CanCreate::default_for(assigned_projects))
    }
}

/// The values `harness` accepts.
pub const HARNESSES: [&str; 2] = ["lean", "guided"];

/// Checks the `harness` of an agent: `lean` or `guided`.
///
/// # Errors
/// [`DomainError::Invalid`] naming the field and the accepted values.
pub fn validate_harness(harness: &str) -> Result<(), DomainError> {
    if HARNESSES.contains(&harness) {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "harness {} is not one of: lean, guided",
            crate::shared::domain::quote(harness)
        )))
    }
}

/// The longest `sandbox.image` accepted, in characters (a registry reference with a digest fits).
pub const MAX_SANDBOX_IMAGE: usize = 256;

/// Checks the `sandbox.image` of an agent: one non-empty token that does not start with `-` (it
/// travels as an argument of `sbx create -t`, never as an option) and has no whitespace or control
/// characters, of at most [`MAX_SANDBOX_IMAGE`] characters. Whether the image exists is the
/// machine's to find out when it makes the sandbox.
///
/// # Errors
/// [`DomainError::Invalid`] naming the field.
pub fn validate_sandbox_image(image: &str) -> Result<(), DomainError> {
    let valid = !image.is_empty()
        && !image.starts_with('-')
        && image.chars().count() <= MAX_SANDBOX_IMAGE
        && !image.chars().any(|c| c.is_whitespace() || c.is_control());
    if valid {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "sandbox.image {} is not an image reference (one word with no spaces or control characters, not starting with `-`, at most {MAX_SANDBOX_IMAGE} characters)",
            crate::shared::domain::quote(image)
        )))
    }
}

/// The name of the template an agent is made from when none is asked for.
pub const DEFAULT_TEMPLATE: &str = "generic";

/// A starting point for an agent (S12): what a new agent is born with so it is not empty and its
/// owner edits it from a guide. Creating an agent copies the template; the agent keeps only its
/// name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTemplate {
    /// Its name (`generic`): what an agent records as its origin.
    pub name: String,
    /// One line on what it is for.
    pub description: String,
    /// The instructions a new agent starts with.
    pub instructions: String,
    /// The skills a new agent loads.
    pub skills: Vec<String>,
    /// The profile a new agent starts with.
    pub profile: AgentProfile,
    /// How it talks.
    pub talk: TalkConfig,
    /// The runs of it that may be active at once.
    pub max_parallel_runs: Option<u32>,
    /// The guardrails a new agent starts with.
    pub guardrails: Guardrails,
}
