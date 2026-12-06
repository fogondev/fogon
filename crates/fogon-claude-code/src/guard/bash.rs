//! The `Bash` tool: forbidden patterns, segments, redirections and the command allowlist.

use std::sync::LazyLock;

use regex::Regex;

use super::paths::{Context, check_write};
use super::policy::Policy;
use super::shell::{shlex_split, split_segments};
use super::{Blocked, Check};

/// Read-only helpers every role may run on top of its own commands.
///
/// If a builtin is ever added here, check whether it assigns variables or evaluates arithmetic
/// (`printf`, `test` and `[` do, see `check_helper`).
const SAFE_COMMANDS: [&str; 27] = [
    "cat", "cd", "cut", "diff", "echo", "false", "file", "find", "grep", "head", "jq", "ls",
    "mkdir", "printf", "pwd", "realpath", "rg", "sort", "stat", "tail", "test", "tr", "true",
    "uniq", "wc", "which", "[",
];

/// The only variables a command may set (S22). None is an integer special parameter, which zsh
/// evaluates as arithmetic, and none redirects a program or loads code.
const ASSIGNABLE: [&str; 15] = [
    "RUST_LOG",
    "RUST_BACKTRACE",
    "CARGO_TERM_COLOR",
    "NO_COLOR",
    "CI",
    "TZ",
    "LANG",
    "LC_ALL",
    "NODE_ENV",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_DATE",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_COMMITTER_DATE",
];

/// Never allowed as the command of a segment.
const FORBIDDEN_COMMANDS: [(&str, &str); 12] = [
    ("sudo", "privilege escalation"),
    ("su", "privilege escalation"),
    ("eval", "dynamic execution"),
    ("exec", "dynamic execution"),
    ("source", "dynamic execution"),
    (".", "dynamic execution"),
    ("env", "reading the environment"),
    ("printenv", "reading the environment"),
    ("export", "reading the environment"),
    ("declare", "reading the environment"),
    ("set", "reading the environment"),
    ("typeset", "reading the environment"),
];

/// `git` plus its global options before the subcommand.
const GIT: &str = r"\bgit(?:\s+-[^\s;&|]+(?:\s+[^-\s;&|][^\s;&|]*)?)*\s+";
const HOME: &str = r#"(~|\$HOME|\$\{HOME\}|/Users/[^/\s;&|'"]+|/home/[^/\s;&|'"]+)"#;

enum Matcher {
    Pattern(Regex),
    /// `git config` anywhere, unless followed by a read-only option (no lookahead in `regex`).
    GitConfig(Regex, Regex),
}

impl Matcher {
    fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Pattern(re) => re.is_match(text),
            Self::GitConfig(config, read_only) => config
                .find_iter(text)
                .any(|found| !read_only.is_match(&text[found.end()..])),
        }
    }
}

/// The compiled patterns of the guard.
pub(super) struct Rules {
    forbidden: Vec<(Matcher, &'static str)>,
    redirect: Regex,
    target: Regex,
    assignment: Regex,
    /// The credential patterns, as applied to resolved paths by the read tools.
    pub(super) credential_paths: Vec<Regex>,
}

fn pattern(text: &str) -> Result<Matcher, regex::Error> {
    Regex::new(text).map(Matcher::Pattern)
}

fn build() -> Result<Rules, regex::Error> {
    let tokens = r"CLAUDE_CODE_OAUTH_TOKEN|MULTICA_TOKEN|_API_TOKEN|GH_TOKEN|GITHUB_TOKEN";
    let files = r"claude-oauth-token|github-token|\.netrc|(~|\$HOME|/Users/[^/]+)/(\.multica|\.ssh|\.config/gh|\.claude)(/|(?m:$))";
    let forbidden = vec![
        (pattern(r"\$\(|`")?, "command substitution"),
        (pattern(tokens)?, "reading credentials"),
        (pattern(files)?, "reading credentials"),
        (
            pattern(&format!(
                r"{GIT}push\b.*(--force|-f\b|--mirror|--delete|\s:)"
            ))?,
            "destructive git push",
        ),
        (
            pattern(&format!(r"{GIT}push\b.*\b(main|master|develop)\b"))?,
            "pushing to a protected branch",
        ),
        (
            pattern(
                r"\bgit(?:\s+-[^\s;&|]+(?:\s+[^-\s;&|][^\s;&|]*)?)*?\s+(?:-c\b|--config-env\b)",
            )?,
            "changing git configuration",
        ),
        (
            Matcher::GitConfig(
                Regex::new(&format!(r"{GIT}config\b"))?,
                Regex::new(r"^\s+(?:--get|--get-all|--get-regexp|--list|-l)\b")?,
            ),
            "changing git configuration",
        ),
        (
            pattern(r"\bgh\s+pr\s+merge\b")?,
            "merging is the human's decision",
        ),
        (
            pattern(r"\bgh\s+(repo\s+delete|secret|auth|api)\b")?,
            "GitHub admin or raw API",
        ),
        (
            pattern(r"\bfind\b.*\s-(exec|execdir|delete|ok|okdir)\b")?,
            "find with side effects",
        ),
        (
            pattern(r"\bsed\b.*\s-i\b")?,
            "in-place edit through the shell",
        ),
        (
            pattern(r"\b(bash|sh|zsh|python3?|node|ruby|perl)\s+-c\b")?,
            "inline interpreter",
        ),
        // Stricter than guard.py (S13, S15, S19).
        (pattern(r"[<>=]\(")?, "process substitution"),
        (
            pattern(&format!(r"{HOME}/\.fogon\b"))?,
            "reading credentials",
        ),
        (
            pattern(&format!(r#"(^|[\s=<>'"]){HOME}/?([\s;&|'"]|$)"#))?,
            "reading credentials",
        ),
        (pattern(r"\$\{\(")?, "zsh expansion flags"),
        (
            pattern(r#"[*?\]]\([^)\s]*(e[:'"]|\+|\[)"#)?,
            "zsh glob qualifier",
        ),
        // S26, S28: arithmetic and `{name}>file` assign variables.
        (pattern(r"\$\[")?, "arithmetic in a command"),
        (
            pattern(r"\{[A-Za-z_][A-Za-z0-9_]*\}[<>]")?,
            "changing how commands are found",
        ),
    ];
    Ok(Rules {
        forbidden,
        // The file-descriptor forms come first: `>>&x` must not be read as `>` writing to `>`.
        redirect: Regex::new(r"(\d*>>?&[|!]?|&>>?[|!]?|\d*>>?[|!]?)\s*([^\s;&|]+)")?,
        target: Regex::new(r"^(~/)?[A-Za-z0-9_./+-]+$")?,
        assignment: Regex::new(r"^([A-Za-z_][A-Za-z0-9_]*)(\[[^\]]*\])?(\+?)=")?,
        credential_paths: vec![Regex::new(tokens)?, Regex::new(files)?],
    })
}

static RULES: LazyLock<Result<Rules, regex::Error>> = LazyLock::new(build);

/// The compiled rules, or a block when they cannot be built.
pub(super) fn rules() -> Result<&'static Rules, Blocked> {
    RULES.as_ref().map_err(|_| Blocked::new("internal error"))
}

fn is_file_descriptor(target: &str) -> bool {
    let digits = target.strip_suffix('-').unwrap_or(target);
    target == "-" || (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// `sort -o file` and `find -fprint file` write files although they are read-only helpers (S8).
fn writes_a_file(name: &str, args: &[String]) -> bool {
    match name {
        "sort" => args.iter().any(|arg| {
            arg.starts_with("--output")
                || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('o'))
        }),
        "find" => args
            .iter()
            .any(|arg| matches!(arg.as_str(), "-fprint" | "-fprint0" | "-fprintf" | "-fls")),
        _ => false,
    }
}

/// Splits the leading assignment words of a segment from its command (S22).
fn split_assignments<'a>(words: &'a [String], rules: &Rules) -> (&'a [String], &'a [String]) {
    let count = words
        .iter()
        .take_while(|w| rules.assignment.is_match(w))
        .count();
    words.split_at(count)
}

/// An assignment word is allowed only as a plain `NAME=` of the allowlist.
fn check_assignment(word: &str, rules: &Rules) -> Check {
    let allowed = rules.assignment.captures(word).is_some_and(|found| {
        found.get(2).is_none() && found[3].is_empty() && ASSIGNABLE.contains(&&found[1])
    });
    if allowed {
        Ok(())
    } else {
        Err(Blocked::new("changing how commands are found"))
    }
}

/// Whether a `%` directive list only has string conversions (`%s`, `%b`, `%q`, `%%`).
fn is_string_format(format: &str) -> bool {
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        if chars.next_if_eq(&'%').is_some() {
            continue;
        }
        while chars.next_if(|c| "-+ #0".contains(*c)).is_some() {}
        while chars.next_if(char::is_ascii_digit).is_some() {}
        if chars.next_if_eq(&'.').is_some() {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        }
        if !matches!(chars.next(), Some('s' | 'b' | 'q')) {
            return false;
        }
    }
    true
}

/// `printf` and `test` are safe helpers, but they can assign a variable or evaluate their
/// operand as arithmetic (S27).
fn check_helper(name: &str, args: &[String]) -> Check {
    match name {
        "printf" => {
            if args.iter().any(|arg| arg.starts_with("-v")) {
                return Err(Blocked::new("changing how commands are found"));
            }
            let format = args.first().map_or("", String::as_str);
            if format.starts_with('-') || format.contains(['$', '*']) || !is_string_format(format) {
                return Err(Blocked::new("arithmetic in a command"));
            }
            Ok(())
        }
        "test" | "[" if args.iter().any(|arg| arg == "-t") => {
            Err(Blocked::new("arithmetic in a command"))
        }
        _ => Ok(()),
    }
}

fn check_redirect(
    found: &regex::Captures,
    changes_dir: bool,
    rules: &Rules,
    policy: &Policy,
    ctx: &Context,
) -> Check {
    let (operator, target) = (&found[1], &found[2]);
    let operator = operator.trim_start_matches(|c: char| c.is_ascii_digit());
    if !operator.starts_with('&') && operator.contains('&') && is_file_descriptor(target) {
        return Ok(());
    }
    if target == "/dev/null" {
        return Ok(());
    }
    if target.contains('$') {
        return Err(Blocked::new(format!(
            "write target uses shell expansion: {target}"
        )));
    }
    if !rules.target.is_match(target) {
        return Err(Blocked::new(
            "redirection target needs quoting or expansion",
        ));
    }
    if changes_dir && !(target.starts_with('/') || target.starts_with("~/")) {
        return Err(Blocked::new("redirection after a directory change"));
    }
    check_write(target, policy, ctx)?;
    if operator.ends_with('!') {
        // zsh writes `word`, bash writes `!word`: both must pass.
        check_write(&format!("!{target}"), policy, ctx)?;
    }
    Ok(())
}

/// Blocks a `Bash` command the role may not run.
pub(super) fn check_bash(command: &str, policy: &Policy, ctx: &Context) -> Check {
    let rules = rules()?;
    let text = command
        .replace("\"$MULTICA_CLI_PATH\"", "multica")
        .replace("$MULTICA_CLI_PATH", "multica");
    // S20: the variable is trusted above, so the agent must not be able to change it.
    if text.contains("MULTICA_CLI_PATH") {
        return Err(Blocked::new("changing MULTICA_CLI_PATH"));
    }
    let forbidden = |text: &str| {
        rules
            .forbidden
            .iter()
            .find(|(m, _)| m.is_match(text))
            .map(|(_, reason)| Blocked::new(*reason))
    };
    if let Some(blocked) = forbidden(&text) {
        return Err(blocked);
    }
    let all_words: Vec<Option<Vec<String>>> = split_segments(&text)?
        .into_iter()
        .map(|segment| shlex_split(&rules.redirect.replace_all(segment, " ")))
        .collect();
    // S21: the shell removes quotes, so the patterns also run on the words it would see.
    for words in all_words.iter().flatten() {
        if let Some(blocked) = forbidden(&words.join(" ")) {
            return Err(blocked);
        }
    }
    let changes_dir = all_words.iter().flatten().any(|words| {
        split_assignments(words, rules)
            .1
            .first()
            .is_some_and(|first| matches!(basename(first), "cd" | "pushd"))
    });
    for found in rules.redirect.captures_iter(&text) {
        check_redirect(&found, changes_dir, rules, policy, ctx)?;
    }
    for words in all_words {
        let words = words.ok_or_else(|| Blocked::new("unparsable command"))?;
        let (assignments, words) = split_assignments(&words, rules);
        for word in assignments {
            check_assignment(word, rules)?;
        }
        let Some(first) = words.first() else { continue };
        let name = basename(first);
        if let Some((_, reason)) = FORBIDDEN_COMMANDS.iter().find(|(c, _)| *c == name) {
            return Err(Blocked::new(*reason));
        }
        if first.contains('/') {
            return Err(Blocked::new(format!("command path not allowed: {first}")));
        }
        if !SAFE_COMMANDS.contains(&name) && !policy.commands.iter().any(|c| c == name) {
            return Err(Blocked::new(format!(
                "command not allowed for this role: {name}"
            )));
        }
        if writes_a_file(name, &words[1..]) {
            return Err(Blocked::new("writing through a read-only helper"));
        }
        check_helper(name, &words[1..])?;
    }
    Ok(())
}
