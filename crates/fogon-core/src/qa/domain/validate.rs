use std::collections::BTreeSet;
use std::fmt;

use super::placeholder::{Placeholder, PlaceholderError, placeholders_in};
use super::scenario::{Input, Scenario};
use crate::shared::domain::quote;

/// Names of the environment variables a scenario may set, besides `FOGON_EMULATOR_*`.
const ENV_ALLOWED: [&str; 8] = [
    "NO_COLOR",
    "LANG",
    "LC_ALL",
    "TZ",
    "COLUMNS",
    "LINES",
    "RUST_LOG",
    "RUST_BACKTRACE",
];

/// One reason a scenario is refused: a single line naming the scenario and the field. It never
/// holds a value from the scenario, only quoted (escaped, truncated) names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(String);

impl Refusal {
    /// A refusal with this one-line message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// A scenario that passed [`validate`]. Only the validator builds one, and the runner accepts
/// nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedScenario(Scenario);

impl ValidatedScenario {
    /// The scenario.
    #[must_use]
    pub fn scenario(&self) -> &Scenario {
        &self.0
    }

    /// Every source file of the scenario as `(field, path)`, relative to the checkout.
    #[must_use]
    pub fn sources(&self) -> Vec<(String, &str)> {
        let s = &self.0;
        let mut out: Vec<(String, &str)> = Vec::new();
        for (i, file) in s.files.iter().enumerate() {
            out.push((format!("files[{i}].from"), &file.from));
        }
        if let Some(m) = &s.emulators.multica {
            out.push(("emulators.multica.seed".to_owned(), &m.seed));
        }
        if let Some(p) = &s.emulators.provider {
            out.push(("emulators.provider.script".to_owned(), &p.script));
        }
        out
    }
}

/// Validates a scenario as written, before anything is created or run. Returns every refusal.
///
/// # Errors
/// The list of [`Refusal`]s, never empty.
pub fn validate(scenario: &Scenario) -> Result<ValidatedScenario, Vec<Refusal>> {
    let mut check = Check {
        prefix: format!("scenario {}", quote(&scenario.name)),
        out: Vec::new(),
        uses_multica: scenario.emulators.multica.is_some(),
    };
    check.scenario(scenario);
    if check.out.is_empty() {
        check.part_b(scenario);
    }
    if check.out.is_empty() {
        Ok(ValidatedScenario(scenario.clone()))
    } else {
        Err(check.out)
    }
}

struct Check {
    prefix: String,
    out: Vec<Refusal>,
    uses_multica: bool,
}

impl Check {
    fn refuse(&mut self, field: &str, reason: &str) {
        self.out
            .push(Refusal(format!("{}: {field}: {reason}", self.prefix)));
    }

    fn scenario(&mut self, s: &Scenario) {
        if s.version != 1 {
            self.refuse("version", "only version 1 exists");
        }
        let name_ok = (1..=63).contains(&s.name.len())
            && s.name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !name_ok {
            self.refuse("name", "must be 1 to 63 characters of a-z, 0-9 and -");
        }
        for (i, file) in s.files.iter().enumerate() {
            self.destination(&format!("files[{i}].to"), &file.to);
            self.source(&format!("files[{i}].from"), &file.from);
            if let Some(mode) = &file.mode {
                let b = mode.as_bytes();
                if !(b.len() == 4
                    && b[0] == b'0'
                    && b[1..].iter().all(|c| (b'0'..=b'7').contains(c)))
                {
                    self.refuse(
                        &format!("files[{i}].mode"),
                        "must be an octal mode such as 0600",
                    );
                }
            }
        }
        if let Some(m) = &s.emulators.multica {
            self.source("emulators.multica.seed", &m.seed);
        }
        if let Some(p) = &s.emulators.provider {
            self.source("emulators.provider.script", &p.script);
        }
        for (i, repo) in s.repos.iter().enumerate() {
            self.destination(&format!("repos[{i}].at"), &repo.at);
            if !origin_ok(&repo.origin) {
                self.refuse(
                    &format!("repos[{i}].origin"),
                    "must be an https:// or SSH URL",
                );
            }
        }
        for (link, target) in &s.path_links {
            let field = format!("path_links.{}", quote(link));
            if !link_name_ok(link) {
                self.refuse(&field, "the link name must match [a-z0-9][a-z0-9._-]{0,31}");
            }
            if !program_ok(target) {
                self.refuse(&field, "the target must be the bare name of a built binary");
            }
        }
        for (key, value) in &s.env {
            let field = format!("env.{}", quote(key));
            if !env_key_allowed(key) {
                self.refuse(&field, "this environment variable is not allowed");
            }
            self.value(&field, value);
        }
        if s.steps.is_empty() {
            self.refuse("steps", "at least one step is required");
        }
        for (i, step) in s.steps.iter().enumerate() {
            self.step(i, step);
        }
    }

    fn step(&mut self, i: usize, step: &super::scenario::Step) {
        let at = format!("steps[{i}]");
        if step.name.trim().is_empty() {
            self.refuse(&format!("{at}.name"), "must not be empty");
        }
        match step.run.split_first() {
            None => self.refuse(&format!("{at}.run"), "must not be empty"),
            Some((program, args)) => {
                if !program_ok(program) {
                    self.refuse(
                        &format!("{at}.run[0]"),
                        "must be the bare name of a built binary",
                    );
                }
                for (n, arg) in args.iter().enumerate() {
                    self.value(&format!("{at}.run[{}]", n + 1), arg);
                }
            }
        }
        if let Some(cwd) = &step.cwd {
            self.destination(&format!("{at}.cwd"), cwd);
        }
        if let Some(timeout) = step.timeout_s
            && !(1..=300).contains(&timeout)
        {
            self.refuse(&format!("{at}.timeout_s"), "must be between 1 and 300");
        }
        for (n, input) in step.input.iter().enumerate() {
            let field = format!("{at}.input[{n}]");
            match input {
                Input::Line(line) => self.value(&field, line),
                Input::Wait(wait) => {
                    self.value(&format!("{field}.line"), &wait.line);
                    if let Some(text) = &wait.wait_for {
                        self.value(&format!("{field}.wait_for"), text);
                    }
                }
            }
        }
    }

    /// Rule 1: a path created or used inside the temporary directory.
    fn destination(&mut self, field: &str, path: &str) {
        if let Some(reason) = path_violation(path) {
            self.refuse(field, reason);
        }
    }

    /// Rule 2, as written: relative to the checkout. The filesystem checks are the caller's.
    fn source(&mut self, field: &str, path: &str) {
        if let Some(reason) = path_violation(path) {
            self.refuse(field, reason);
        }
    }

    /// Rule 3, plus placeholders.
    fn value(&mut self, field: &str, value: &str) {
        match placeholders_in(value) {
            Err(PlaceholderError::Unknown) => self.refuse(field, "unknown placeholder"),
            Err(PlaceholderError::Unterminated) => self.refuse(field, "unterminated placeholder"),
            Ok(list) => {
                if !self.uses_multica
                    && list
                        .iter()
                        .any(|p| matches!(p, Placeholder::MulticaUrl | Placeholder::MulticaToken))
                {
                    self.refuse(
                        field,
                        "uses a multica placeholder without emulators.multica",
                    );
                }
            }
        }
        if let Some(reason) = value_violation(value) {
            self.refuse(field, reason);
        }
    }

    /// Keys that need part B of FOGO-74 are refused until it is merged.
    fn part_b(&mut self, s: &Scenario) {
        let mut keys = BTreeSet::new();
        if s.emulators.provider.is_some() {
            keys.insert("emulators.provider");
        }
        if !s.repos.is_empty() {
            keys.insert("repos");
        }
        if !s.path_links.is_empty() {
            keys.insert("path_links");
        }
        for step in &s.steps {
            if step.tty {
                keys.insert("tty");
            }
            if !step.input.is_empty() {
                keys.insert("input");
            }
            if step.interrupt_after_ms.is_some() {
                keys.insert("interrupt_after_ms");
            }
        }
        for key in keys {
            self.refuse(key, "needs part B of FOGO-74");
        }
    }
}

fn segments_have_dotdot(text: &str) -> bool {
    text.split('/').any(|segment| segment == "..")
}

/// A destination or a source, as written, must be relative with no `..`.
fn path_violation(path: &str) -> Option<&'static str> {
    if path.is_empty() {
        Some("must not be empty")
    } else if path.starts_with('/') || path.starts_with('~') {
        Some("must be relative: no leading / or ~")
    } else if segments_have_dotdot(path) {
        Some("must not contain a .. segment")
    } else if path.chars().any(char::is_control) {
        Some("must not contain control characters")
    } else {
        None
    }
}

/// Rule 3: a value, or the part after its first `=`, or the part attached to a short option
/// (`-o/abs`, `-C~/x`), must not be an absolute or home path; no `..` segment; no `file:` URL.
fn value_violation(value: &str) -> Option<&'static str> {
    let after_eq = value.split_once('=').map(|(_, rest)| rest);
    let attached = value
        .strip_prefix('-')
        .filter(|rest| !rest.starts_with('-') && rest.len() > 1)
        .map(|rest| &rest[rest.chars().next().map_or(0, char::len_utf8)..]);
    let candidates = [Some(value), after_eq, attached];
    if value.starts_with('-') && !value.starts_with("--") && value.contains(['/', '~']) {
        return Some("a short option must not carry a path");
    }
    for candidate in candidates.into_iter().flatten() {
        if candidate.starts_with('/') || candidate.starts_with('~') {
            return Some("must not be an absolute or home path");
        }
        if segments_have_dotdot(candidate) {
            return Some("must not contain a .. segment");
        }
        if candidate
            .get(..5)
            .is_some_and(|head| head.eq_ignore_ascii_case("file:"))
        {
            return Some("must not be a file: URL");
        }
    }
    None
}

fn env_key_allowed(key: &str) -> bool {
    ENV_ALLOWED.contains(&key)
        || key.strip_prefix("FOGON_EMULATOR_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
}

fn link_name_ok(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

fn program_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.starts_with('-')
        && name.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

fn origin_ok(origin: &str) -> bool {
    if origin.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if let Some(rest) = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("ssh://"))
    {
        return !rest.is_empty() && !rest.starts_with('/');
    }
    // scp-like: user@host:path
    origin.split_once('@').is_some_and(|(user, rest)| {
        !user.is_empty()
            && !user.starts_with('-')
            && rest.split_once(':').is_some_and(|(host, path)| {
                !host.is_empty() && !host.starts_with('-') && !path.is_empty()
            })
    })
}
