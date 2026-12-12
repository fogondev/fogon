//! The guardrails of an agent and of a project (S8, D138): what the platform enforces around a
//! run, whatever the agent was told. Every value is validated where it enters, so a store and a
//! runtime only ever see a good one.
//!
//! * `commands`: patterns of commands the guard checks. A pattern is plain words
//!   (`git push`, `rm -rf`); it matches a command whose first words are those, word by word. A
//!   matching `deny` always wins; a non-empty `allow` list restricts the agent to its patterns.
//! * `network`: the hosts a run may reach (`github.com`, `*.npmjs.org`): names only, no URL, no
//!   port. A wildcard matches subdomains, never the bare domain.
//! * `limits`: ceilings on a run (`minutes`, `tokens`), the same ones the runtime already enforces
//!   from the profile (D103, D133).
//! * `pr`: the size and the paths of the pull requests a run links; [`PrRules::violations`]
//!   judges one change (T4.3).
//! * `before_start`, `before_done`: the scripts of T4.2.
//!
//! The project's layer and the agent's layer merge with [`Guardrails::layered`].

use std::collections::BTreeSet;

use super::error::DomainError;
use crate::shared::domain::quote;

/// The most entries in one list: a guard that checks thousands of patterns per command is a bug.
pub const MAX_ENTRIES: usize = 200;
const MAX_COMMAND_CHARS: usize = 200;
const MAX_COMMAND_WORDS: usize = 16;
const MAX_HOST_CHARS: usize = 253;
const MAX_LABEL_CHARS: usize = 63;
const MAX_PATH_CHARS: usize = 200;
const MAX_SCRIPT_CHARS: usize = 500;

fn invalid(kind: &str, value: &str, why: &str) -> DomainError {
    DomainError::Invalid(format!("invalid {kind} {}: {why}", quote(value)))
}

/// A pattern of commands: plain words, matched against the first words of a command.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CommandPattern(String);

impl CommandPattern {
    /// Checks and normalizes a pattern (runs of blanks become one space).
    ///
    /// # Errors
    /// [`DomainError::Invalid`] when it is empty, over 200 characters or 16 words, or has a word
    /// with anything but letters, digits and `. _ / : = @ % + , -` (shell syntax such as `;`, `|`,
    /// `&`, `$`, quotes and `*` is not a command pattern).
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return Err(invalid("command pattern", text, "it is empty"));
        }
        let normalized = words.join(" ");
        if normalized.chars().count() > MAX_COMMAND_CHARS {
            return Err(invalid(
                "command pattern",
                text,
                "it is at most 200 characters",
            ));
        }
        if words.len() > MAX_COMMAND_WORDS {
            return Err(invalid("command pattern", text, "it is at most 16 words"));
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || "._/:=@%+,-".contains(c);
        if !normalized.chars().all(|c| c == ' ' || plain(c)) {
            return Err(invalid(
                "command pattern",
                text,
                "it is plain words (letters, digits and . _ / : = @ % + , -); shell syntax such as ; | & $ quotes and * is not allowed",
            ));
        }
        Ok(Self(normalized))
    }

    /// The pattern as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `command` starts with the words of the pattern.
    #[must_use]
    pub fn matches(&self, command: &str) -> bool {
        let mut words = command.split_whitespace();
        self.0.split(' ').all(|want| words.next() == Some(want))
    }
}

/// A host a run may reach: a name (`github.com`) or a wildcard name (`*.npmjs.org`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostPattern(String);

impl HostPattern {
    /// Checks a pattern and lowercases it.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for a URL, a path, a port, a user, a blank, an IPv6 or any
    /// character outside `a-z 0-9 -` and `.`, a label that is empty, over 63 characters or starts
    /// or ends with `-`, a name over 253 characters, or a wildcard that is not `*.` followed by a
    /// domain of at least two labels (`*.com` would open a whole top-level domain).
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let lower = text.to_ascii_lowercase();
        let (wild, name) = match lower.strip_prefix("*.") {
            Some(rest) => (true, rest),
            None => (false, lower.as_str()),
        };
        let bad = |why: &str| Err(invalid("host pattern", text, why));
        if name.is_empty() {
            return bad("it is empty");
        }
        if lower.contains("://") || lower.contains('/') {
            return bad("it is a host name, not a URL or a path");
        }
        if lower.contains(':') {
            return bad("it has no port: allowing a host allows every port");
        }
        if name.len() > MAX_HOST_CHARS {
            return bad("it is at most 253 characters");
        }
        let labels: Vec<&str> = name.split('.').collect();
        for label in &labels {
            if label.is_empty() {
                return bad("it has an empty label");
            }
            if label.len() > MAX_LABEL_CHARS {
                return bad("a label is at most 63 characters");
            }
            if label.starts_with('-') || label.ends_with('-') {
                return bad("a label does not start or end with -");
            }
            if !label
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return bad("it is letters, digits, - and . only (a wildcard is a leading *.)");
            }
        }
        if wild && labels.len() < 2 {
            return bad("a wildcard needs a domain of at least two labels, like *.example.com");
        }
        Ok(Self(lower))
    }

    /// The pattern as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `host` is the name, or (for a wildcard) a subdomain of it.
    #[must_use]
    pub fn matches(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        match self.0.strip_prefix("*.") {
            Some(base) => host
                .strip_suffix(base)
                .and_then(|head| head.strip_suffix('.'))
                .is_some_and(|label| !label.is_empty()),
            None => host == self.0,
        }
    }
}

/// A path of a repository that a pull request may not touch: a relative glob (`.github/**`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PathPattern(String);

impl PathPattern {
    /// Checks a pattern.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] when it is empty, over 200 characters, absolute, has a `.`, `..` or
    /// empty segment, a backslash or a control character.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let bad = |why: &str| Err(invalid("path pattern", text, why));
        if text.is_empty() {
            return bad("it is empty");
        }
        if text.chars().count() > MAX_PATH_CHARS {
            return bad("it is at most 200 characters");
        }
        if text.starts_with('/') {
            return bad("it is relative to the repository");
        }
        if text.contains('\\') || text.chars().any(char::is_control) {
            return bad("it uses / and no control characters");
        }
        let body = text.strip_suffix('/').unwrap_or(text);
        if body
            .split('/')
            .any(|segment| segment.is_empty() || segment == ".." || segment == ".")
        {
            // A `.` segment never matches a path git reports: refuse it rather than never match.
            return bad("it has no empty, . or .. segment");
        }
        Ok(Self(text.to_owned()))
    }

    /// The pattern as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `path` (relative to the repository, `/`-separated) is the pattern or inside it.
    /// `*` is any run of characters inside one segment, `?` one character, `**` any number of
    /// segments (none included); a pattern that names a directory (`migrations`, `migrations/`)
    /// covers everything under it. The match is anchored at the repository root and keeps case.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let pattern: Vec<&str> = self.0.trim_end_matches('/').split('/').collect();
        let path: Vec<&str> = path.trim_start_matches("./").split('/').collect();
        (1..=path.len()).any(|take| segments_match(&pattern, &path[..take]))
    }
}

fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| segments_match(rest, &path[skip..])),
        Some((first, rest)) => path
            .split_first()
            .is_some_and(|(head, tail)| word_matches(first, head) && segments_match(rest, tail)),
    }
}

/// One segment against `*` and `?`.
fn word_matches(pattern: &str, word: &str) -> bool {
    let (pattern, word): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), word.chars().collect());
    let (mut p, mut w, mut star, mut resume) = (0, 0, None, 0);
    while w < word.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == word[w]) {
            p += 1;
            w += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            resume = w;
            p += 1;
        } else if let Some(at) = star {
            p = at + 1;
            resume += 1;
            w = resume;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// A command line a hook runs (`before_start`, `before_done`): one line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GuardScript(String);

impl GuardScript {
    /// Checks a script and trims it.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] when it is empty, over 500 characters, or has more than one line.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let trimmed = text.trim();
        let bad = |why: &str| Err(invalid("script", text, why));
        if trimmed.is_empty() {
            return bad("it is empty");
        }
        if trimmed.chars().count() > MAX_SCRIPT_CHARS {
            return bad("it is at most 500 characters");
        }
        if trimmed.chars().any(char::is_control) {
            return bad("it is one line: put longer ones in a script of the repository");
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// The script as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The patterns of commands a run may or may not use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandRules {
    /// When not empty, only commands that match one of these.
    pub allow: Vec<CommandPattern>,
    /// Commands that never run, even when an allow pattern matches.
    pub deny: Vec<CommandPattern>,
}

/// The hosts a run may reach.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkRules {
    /// The allowed hosts, on top of the ones Fogón computes (D144).
    pub allow: Vec<HostPattern>,
}

/// The ceilings on a run; none means no ceiling of its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GuardLimits {
    /// Minutes of wall clock (the runtime cuts the run at 120 %, D103).
    pub minutes: Option<u32>,
    /// Tokens the run may use (the runtime cuts the run at 120 %, D133).
    pub tokens: Option<u64>,
}

impl GuardLimits {
    /// The minutes a run may take: the profile's (or the default), lowered to the guardrails'
    /// when they are stricter.
    #[must_use]
    pub fn cap_minutes(self, profile_minutes: u32) -> u32 {
        self.minutes
            .map_or(profile_minutes, |m| m.min(profile_minutes))
    }

    /// The tokens a run may use: the profile's, lowered to the guardrails' when they are
    /// stricter; the guardrails' alone when the profile has none.
    #[must_use]
    pub fn cap_tokens(self, profile_tokens: Option<u64>) -> Option<u64> {
        stricter(self.tokens, profile_tokens)
    }
}

/// The rules of the pull requests a run opens (T4.3: validated now, enforced later).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrRules {
    /// The most lines (added plus deleted) a pull request may change.
    pub max_lines: Option<u32>,
    /// The paths a pull request may not touch.
    pub protected_paths: Vec<PathPattern>,
}

/// What a pull request changes: the numbers GitHub reports and the paths of its files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullChange {
    /// Lines added.
    pub additions: u64,
    /// Lines deleted.
    pub deletions: u64,
    /// The path of every file it changes (a rename names both the old and the new path).
    pub files: Vec<String>,
}

/// The most protected paths a refusal names; the rest is counted.
const SHOWN_PATHS: usize = 10;

impl PrRules {
    /// Whether no rule is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.max_lines.is_none() && self.protected_paths.is_empty()
    }

    /// Why `change` breaks the rules, one sentence per broken rule naming the numbers or the
    /// paths; empty when it breaks none. `max_lines` counts additions plus deletions.
    #[must_use]
    pub fn violations(&self, change: &PullChange) -> Vec<String> {
        let mut found = Vec::new();
        let lines = change.additions.saturating_add(change.deletions);
        if let Some(max) = self.max_lines
            && lines > u64::from(max)
        {
            found.push(format!(
                "it changes {lines} lines ({} added + {} deleted), over the {max} that guardrails.pr.max_lines allows",
                change.additions, change.deletions
            ));
        }
        let mut hits: Vec<String> = Vec::new();
        for file in &change.files {
            if let Some(rule) = self.protected_paths.iter().find(|rule| rule.matches(file)) {
                hits.push(format!(
                    "{file} (guardrails.pr.protected_paths {:?})",
                    rule.as_str()
                ));
            }
        }
        hits.dedup();
        if !hits.is_empty() {
            let more = hits.len().saturating_sub(SHOWN_PATHS);
            hits.truncate(SHOWN_PATHS);
            let tail = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            found.push(format!(
                "it touches protected paths: {}{tail}",
                hits.join(", ")
            ));
        }
        found
    }
}

/// What the platform enforces around the runs of an agent or a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guardrails {
    /// Which commands run.
    pub commands: CommandRules,
    /// Which hosts are reachable.
    pub network: NetworkRules,
    /// The ceilings on a run.
    pub limits: GuardLimits,
    /// The pull request rules (T4.3).
    pub pr: PrRules,
    /// Scripts that must pass before the run starts (T4.2).
    pub before_start: Vec<GuardScript>,
    /// Scripts that must pass before the run may finish (T4.2).
    pub before_done: Vec<GuardScript>,
}

fn sorted<T: Ord + Clone>(items: &[T]) -> Vec<T> {
    items
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn ordered_unique<T: Ord + Clone>(first: &[T], then: &[T]) -> Vec<T> {
    let mut seen = BTreeSet::new();
    first
        .iter()
        .chain(then)
        .filter(|item| seen.insert((*item).clone()))
        .cloned()
        .collect()
}

fn stricter<T: Ord>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

impl Guardrails {
    /// Whether nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Checks what the types cannot: numbers of at least 1 and lists of at most
    /// [`MAX_ENTRIES`].
    ///
    /// # Errors
    /// [`DomainError::Invalid`] naming the field and the value.
    pub fn validate(&self) -> Result<(), DomainError> {
        let at_least_one = |field: &str, value: Option<u64>| match value {
            Some(0) => Err(DomainError::Invalid(format!(
                "{field} must be at least 1, got 0 (leave it out for no ceiling)"
            ))),
            _ => Ok(()),
        };
        at_least_one(
            "guardrails.limits.minutes",
            self.limits.minutes.map(u64::from),
        )?;
        at_least_one("guardrails.limits.tokens", self.limits.tokens)?;
        at_least_one("guardrails.pr.max_lines", self.pr.max_lines.map(u64::from))?;
        let lengths = [
            ("guardrails.commands.allow", self.commands.allow.len()),
            ("guardrails.commands.deny", self.commands.deny.len()),
            ("guardrails.network.allow", self.network.allow.len()),
            (
                "guardrails.pr.protected_paths",
                self.pr.protected_paths.len(),
            ),
            ("guardrails.before_start", self.before_start.len()),
            ("guardrails.before_done", self.before_done.len()),
        ];
        for (field, len) in lengths {
            if len > MAX_ENTRIES {
                return Err(DomainError::Invalid(format!(
                    "{field} has {len} entries, at most {MAX_ENTRIES}"
                )));
            }
        }
        Ok(())
    }

    /// The same guardrails in canonical form: unordered lists sorted without repeats (scripts keep
    /// their order, without repeats), so what is stored, applied and exported compares equal.
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            commands: CommandRules {
                allow: sorted(&self.commands.allow),
                deny: sorted(&self.commands.deny),
            },
            network: NetworkRules {
                allow: sorted(&self.network.allow),
            },
            limits: self.limits,
            pr: PrRules {
                max_lines: self.pr.max_lines,
                protected_paths: sorted(&self.pr.protected_paths),
            },
            before_start: ordered_unique(&self.before_start, &[]),
            before_done: ordered_unique(&self.before_done, &[]),
        }
    }

    /// The guardrails a run gets from its project's layer and its agent's: lists are unioned
    /// (a deny of either layer binds, an allow of either layer adds), limits and `max_lines` take
    /// the stricter value, and scripts keep the project's first. The result is normalized.
    #[must_use]
    pub fn layered(project: &Self, agent: &Self) -> Self {
        let both = |a: &[CommandPattern], b: &[CommandPattern]| [a, b].concat();
        Self {
            commands: CommandRules {
                allow: both(&project.commands.allow, &agent.commands.allow),
                deny: both(&project.commands.deny, &agent.commands.deny),
            },
            network: NetworkRules {
                allow: [
                    project.network.allow.as_slice(),
                    agent.network.allow.as_slice(),
                ]
                .concat(),
            },
            limits: GuardLimits {
                minutes: stricter(project.limits.minutes, agent.limits.minutes),
                tokens: stricter(project.limits.tokens, agent.limits.tokens),
            },
            pr: PrRules {
                max_lines: stricter(project.pr.max_lines, agent.pr.max_lines),
                protected_paths: [
                    project.pr.protected_paths.as_slice(),
                    agent.pr.protected_paths.as_slice(),
                ]
                .concat(),
            },
            before_start: ordered_unique(&project.before_start, &agent.before_start),
            before_done: ordered_unique(&project.before_done, &agent.before_done),
        }
        .normalized()
    }

    /// Whether a command may run: no `deny` pattern matches it and, when there is an `allow`
    /// list, one of its patterns does.
    #[must_use]
    pub fn command_allowed(&self, command: &str) -> bool {
        if self.commands.deny.iter().any(|p| p.matches(command)) {
            return false;
        }
        self.commands.allow.is_empty() || self.commands.allow.iter().any(|p| p.matches(command))
    }
}
