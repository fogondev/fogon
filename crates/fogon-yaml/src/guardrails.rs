//! The `guardrails:` block of an agent or a project (S8), shared by the apply file and the agent
//! templates. An unknown key is an error and every value goes through the domain's validation, so
//! the message names the field and the bad value (`guardrails.network.allow[0]: ...`).
//!
//! ```yaml
//! guardrails:
//!   commands:
//!     allow: ["git", "cargo"]
//!     deny: ["git push --force", "rm -rf"]
//!   network:
//!     allow: ["github.com", "*.crates.io"]
//!   limits:
//!     minutes: 60
//!     tokens: 800000
//!   pr:
//!     max_lines: 400
//!     protected_paths: [".github/**"]
//!   before_start: ["make deps"]
//!   before_done: ["make check"]
//! ```

use std::fmt::Write as _;

use fogon_core::work::application::wire::{
    CommandRulesDto, GuardLimitsDto, GuardrailsDto, NetworkRulesDto, PrRulesDto,
};
use fogon_core::work::domain::{DomainError, Guardrails};
use serde::Deserialize;

use crate::declared::put_list;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GuardrailsYaml {
    #[serde(default)]
    commands: CommandsYaml,
    #[serde(default)]
    network: NetworkYaml,
    #[serde(default)]
    limits: LimitsYaml,
    #[serde(default)]
    pr: PrYaml,
    #[serde(default)]
    before_start: Vec<String>,
    #[serde(default)]
    before_done: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandsYaml {
    #[serde(default)]
    allow: Vec<String>,
    #[serde(default)]
    deny: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkYaml {
    #[serde(default)]
    allow: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsYaml {
    minutes: Option<u32>,
    tokens: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PrYaml {
    max_lines: Option<u32>,
    #[serde(default)]
    protected_paths: Vec<String>,
}

impl GuardrailsYaml {
    /// The validated guardrails.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] naming the field and the value.
    pub(crate) fn into_domain(self) -> Result<Guardrails, DomainError> {
        Guardrails::try_from(GuardrailsDto {
            commands: CommandRulesDto {
                allow: self.commands.allow,
                deny: self.commands.deny,
            },
            network: NetworkRulesDto {
                allow: self.network.allow,
            },
            limits: GuardLimitsDto {
                minutes: self.limits.minutes,
                tokens: self.limits.tokens,
            },
            pr: PrRulesDto {
                max_lines: self.pr.max_lines,
                protected_paths: self.pr.protected_paths,
            },
            before_start: self.before_start,
            before_done: self.before_done,
        })
    }
}

/// Writes `guardrails:` at `indent` (nothing when empty and not `explicit`; `guardrails: {}` when
/// empty and explicit, which is how a file clears a project's).
pub(crate) fn render_guardrails(
    out: &mut String,
    indent: usize,
    guardrails: &Guardrails,
    explicit: bool,
) {
    let pad = " ".repeat(indent);
    if guardrails.is_empty() {
        if explicit {
            let _ = writeln!(out, "{pad}guardrails: {{}}");
        }
        return;
    }
    let _ = writeln!(out, "{pad}guardrails:");
    let dto = GuardrailsDto::from(guardrails);
    let inner = indent + 2;
    let section = |out: &mut String, key: &str, lists: &[(&str, &[String])]| {
        if lists.iter().all(|(_, items)| items.is_empty()) {
            return;
        }
        let _ = writeln!(out, "{}{key}:", " ".repeat(inner));
        for (name, items) in lists {
            if !items.is_empty() {
                put_list(out, inner + 2, name, items);
            }
        }
    };
    section(
        out,
        "commands",
        &[("allow", &dto.commands.allow), ("deny", &dto.commands.deny)],
    );
    section(out, "network", &[("allow", &dto.network.allow)]);
    if dto.limits.minutes.is_some() || dto.limits.tokens.is_some() {
        let _ = writeln!(out, "{}limits:", " ".repeat(inner));
        if let Some(minutes) = dto.limits.minutes {
            let _ = writeln!(out, "{}minutes: {minutes}", " ".repeat(inner + 2));
        }
        if let Some(tokens) = dto.limits.tokens {
            let _ = writeln!(out, "{}tokens: {tokens}", " ".repeat(inner + 2));
        }
    }
    if dto.pr.max_lines.is_some() {
        let _ = writeln!(out, "{}pr:", " ".repeat(inner));
        if let Some(lines) = dto.pr.max_lines {
            let _ = writeln!(out, "{}max_lines: {lines}", " ".repeat(inner + 2));
        }
        if !dto.pr.protected_paths.is_empty() {
            put_list(out, inner + 2, "protected_paths", &dto.pr.protected_paths);
        }
    } else {
        section(out, "pr", &[("protected_paths", &dto.pr.protected_paths)]);
    }
    for (key, scripts) in [
        ("before_start", &dto.before_start),
        ("before_done", &dto.before_done),
    ] {
        if !scripts.is_empty() {
            put_list(out, inner, key, scripts);
        }
    }
}
