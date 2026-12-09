//! The `Bash` tool: forbidden patterns, segments, redirections and the command allowlist.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::arguments::check_arguments;
use super::git_scope::Scope;
use super::multica::check_multica;
use super::open::{
    Directories, check_gh_api_read, check_opened_arguments, is_local_variable, is_plain_parameter,
};
use super::paths::{Context, check_write};
use super::policy::Policy;
use super::protected::Protected;
use super::shell::{Expansion, ExpansionKind, Scan, Segment, scan, shlex_split};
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
const FORBIDDEN_COMMANDS: [(&str, &str); 29] = [
    // L1 (FOGO-79): launchers run another command the guard cannot read.
    ("xargs", "running another command"),
    ("nohup", "running another command"),
    ("nice", "running another command"),
    ("timeout", "running another command"),
    ("gtimeout", "running another command"),
    ("time", "running another command"),
    ("command", "running another command"),
    ("builtin", "running another command"),
    ("stdbuf", "running another command"),
    ("watch", "running another command"),
    ("parallel", "running another command"),
    ("script", "running another command"),
    ("unbuffer", "running another command"),
    ("setsid", "running another command"),
    ("caffeinate", "running another command"),
    ("chroot", "running another command"),
    ("flock", "running another command"),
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

const INLINE_INTERPRETER: &str = "inline interpreter";
/// `gh api`: closed by the allow-lists, read-only under an open policy (D83).
const GH_API: &str = r"\bgh\s+api\b";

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
    /// The `forbidden` entries an open policy skips (D83), by position.
    opened: Vec<usize>,
    redirect: Regex,
    /// The target of a redirection, read from the original text after its operator.
    target_word: Regex,
    target: Regex,
    assignment: Regex,
    /// The credential patterns, as applied to resolved paths by the read tools.
    pub(super) credential_paths: Vec<Regex>,
}

fn pattern(text: &str) -> Result<Matcher, regex::Error> {
    Regex::new(text).map(Matcher::Pattern)
}

fn build() -> Result<Rules, regex::Error> {
    let tokens = r"CLAUDE_CODE_OAUTH_TOKEN|MULTICA_TOKEN|_API_TOKEN|GH_TOKEN|GITHUB_TOKEN|BRASA_DB";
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
            pattern(r"\bgh\s+(repo\s+delete|secret|auth)\b")?,
            "GitHub admin or raw API",
        ),
        (pattern(GH_API)?, "GitHub admin or raw API"),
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
            INLINE_INTERPRETER,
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
    let opened = opened_entries(&forbidden);
    Ok(Rules {
        forbidden,
        opened,
        // The file-descriptor forms come first: `>>&x` must not be read as `>` writing to `>`.
        redirect: Regex::new(r"(\d*>>?&[|!]?|&>>?[|!]?|\d*>>?[|!]?)\s*([^\s;&|]+)")?,
        target_word: Regex::new(r"^\s*([^\s;&|]+)")?,
        target: Regex::new(r"^(~/)?[A-Za-z0-9_./+-]+$")?,
        assignment: Regex::new(r"^([A-Za-z_][A-Za-z0-9_]*)(\[[^\]]*\])?(\+?)=")?,
        credential_paths: vec![Regex::new(tokens)?, Regex::new(files)?],
    })
}

/// The positions of the `forbidden` entries an open policy skips (D83).
fn opened_entries(forbidden: &[(Matcher, &'static str)]) -> Vec<usize> {
    forbidden
        .iter()
        .enumerate()
        .filter(|(_, (matcher, reason))| {
            *reason == INLINE_INTERPRETER
                || matches!(matcher, Matcher::Pattern(re) if re.as_str() == GH_API)
        })
        .map(|(at, _)| at)
        .collect()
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
fn check_assignment(word: &str, rules: &Rules, open: bool) -> Check {
    let allowed = rules.assignment.captures(word).is_some_and(|found| {
        found.get(2).is_none()
            && found[3].is_empty()
            && (ASSIGNABLE.contains(&&found[1]) || (open && is_local_variable(&found[1])))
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

/// Where a redirection found in the mask starts and ends, with its target read from the
/// original text (so a quoted target cannot look plain). `None` when no target can be read.
fn redirection<'a>(
    found: &regex::Captures,
    base: usize,
    text: &'a str,
    rules: &Rules,
) -> (Range<usize>, &'a str, Option<&'a str>) {
    let (whole, operator) = (found.get(0), found.get(1));
    let start = base + whole.map_or(0, |m| m.start());
    let op_end = base + operator.map_or(0, |m| m.end());
    let target = rules
        .target_word
        .captures(&text[op_end..])
        .and_then(|t| t.get(1).zip(t.get(0)));
    let operator = &text[start..op_end];
    match target {
        Some((word, all)) => (
            start..op_end + all.end(),
            operator,
            Some(&text[op_end + word.start()..op_end + word.end()]),
        ),
        None => (start..op_end, operator, None),
    }
}

fn check_redirect(
    (operator, target): (&str, Option<&str>),
    changes_dir: bool,
    rules: &Rules,
    policy: &Policy,
    ctx: &Context,
) -> Check {
    let target =
        target.ok_or_else(|| Blocked::new("redirection target needs quoting or expansion"))?;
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

/// The interpreters of the `inline interpreter` pattern.
const INTERPRETERS: [&str; 8] = [
    "bash", "sh", "zsh", "python", "python3", "node", "ruby", "perl",
];

/// The text of a segment without its redirections (operator and target, read from the original
/// text) and here-document operators. Nothing inside quotes is removed: it is masked.
fn without_redirections(segment: &Segment, scan: &Scan, text: &str, rules: &Rules) -> String {
    let mut spans: Vec<Range<usize>> = scan
        .heredoc_ops
        .iter()
        .filter(|op| segment.range.contains(&op.start))
        .cloned()
        .collect();
    let masked = &scan.masked[segment.range.clone()];
    for found in rules.redirect.captures_iter(masked) {
        let (removed, ..) = redirection(&found, segment.range.start, text, rules);
        spans.push(removed);
    }
    spans.sort_by_key(|span| span.start);
    let mut out = String::new();
    let mut from = segment.range.start;
    for span in spans {
        if span.start >= from {
            out.push_str(&text[from..span.start]);
            out.push(' ');
        }
        from = from.max(span.end.min(segment.range.end));
    }
    out.push_str(&text[from..segment.range.end]);
    out
}

/// FOGO-35: every word of every command is checked as a path.
fn check_paths(all_words: &[Option<Vec<String>>], rules: &Rules, ctx: &Context) -> Check {
    let commands: Vec<&[String]> = all_words
        .iter()
        .flatten()
        .map(|words| split_assignments(words, rules).1)
        .collect();
    Protected::new(ctx).check_command(&commands)
}

/// The text without the bodies of quoted here-documents, which are literal.
fn without_literal_bodies(text: &str, scan: &Scan) -> String {
    let mut visible = String::with_capacity(text.len());
    let mut from = 0;
    for body in &scan.literal_bodies {
        visible.push_str(&text[from..body.start]);
        from = body.end;
    }
    visible.push_str(&text[from..]);
    visible
}

/// Whether the command of a segment is `cd` or `pushd`.
fn is_directory_change(words: &[String], rules: &Rules) -> bool {
    split_assignments(words, rules)
        .1
        .first()
        .is_some_and(|first| matches!(basename(first), "cd" | "pushd"))
}

/// The one command entry that names a subcommand (D53): the QA runner.
const QA_RUN_ENTRY: &str = "fogon qa run";

/// The entry that lets a role post its header with `fogon handoff` (E-001, toggle `handoff_tool`).
const HANDOFF_ENTRY: &str = fogon_core::workflow::domain::ci_gate::HANDOFF_ENTRY;

/// Whether the role's `commands` allow this command. `fogon` passes only through the entries
/// `fogon qa run` (with `qa run` as its first two arguments) and `fogon handoff` (with `handoff`
/// as its first argument): `fogon qa`, `fogon qa <other>`, `fogon handoffx` and every other
/// subcommand stay refused.
fn command_listed(name: &str, args: &[String], policy: &Policy) -> bool {
    if name == "fogon" {
        let listed = |entry: &str| policy.commands.iter().any(|c| c == entry);
        return (listed(QA_RUN_ENTRY)
            && matches!(args, [qa, run, ..] if qa == "qa" && run == "run"))
            || (listed(HANDOFF_ENTRY) && matches!(args, [first, ..] if first == "handoff"));
    }
    policy.commands.iter().any(|c| c == name)
}

/// FOGO-79: the `multica` allow-list and the options that make a tool run another command.
fn check_command_arguments(
    name: &str,
    args: &[String],
    (policy, ctx, moved): (&Policy, &Context, bool),
    posts: bool,
    scope: Option<&mut Scope>,
) -> Check {
    match (name, scope) {
        ("multica", _) => check_multica(args, (policy, ctx, moved), posts)?,
        ("git", Some(scope)) => scope.check_git(args)?,
        ("cd" | "pushd", Some(scope)) => scope.change_directory(args),
        // The rules every role has (aliases, extensions, `api`) are reported before the list.
        ("gh", _) => {
            check_arguments(name, args)?;
            check_gh_list(args, policy)?;
        }
        _ => {}
    }
    check_arguments(name, args)
}

/// Where the segments that are a `cd` or `pushd` are in the text.
fn directory_change_ranges(
    all_words: &[Option<Vec<String>>],
    scan: &Scan,
    rules: &Rules,
) -> Vec<Range<usize>> {
    all_words
        .iter()
        .zip(&scan.segments)
        .filter(|(words, _)| {
            words
                .as_ref()
                .is_some_and(|w| is_directory_change(w, rules))
        })
        .map(|(_, segment)| segment.range.clone())
        .collect()
}

/// Whether a `cd` or `pushd` came earlier on the line: it moves where relative paths point,
/// whatever the separator.
fn moved_before(directory_changes: &[Range<usize>], segment: &Segment) -> bool {
    directory_changes
        .iter()
        .any(|r| r.start < segment.range.start)
}

/// FOGO-74: with a `gh` list, only a command whose first two words match an entry passes.
fn check_gh_list(args: &[String], policy: &Policy) -> Check {
    if policy.open_commands && args.first().is_some_and(|sub| sub == "api") {
        return check_gh_api_read(args);
    }
    let Some(list) = &policy.gh else {
        return Ok(());
    };
    if matches!(args, [only] if only == "--help" || only == "--version") {
        return Ok(());
    }
    let pair = args.get(..2).map(|two| two.join(" "));
    if pair.is_some_and(|pair| list.contains(&pair)) {
        Ok(())
    } else {
        let shown: String = args.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
        Err(Blocked::new(format!(
            "gh subcommand not allowed for this role: {}",
            shown.chars().take(60).collect::<String>()
        )))
    }
}

/// A segment's command must be on the role's lists, unless the policy is open (D83): then an
/// unlisted command runs, and every file it names must be one the role may write.
fn check_listed(
    words: &[String],
    policy: &Policy,
    ctx: &Context,
    directories: &mut Directories,
) -> Check {
    let Some(first) = words.first() else {
        return Ok(());
    };
    let name = basename(first);
    let open = policy.open_commands;
    if first.contains('/') && !open {
        return Err(Blocked::new(format!("command path not allowed: {first}")));
    }
    let listed = !first.contains('/')
        && (SAFE_COMMANDS.contains(&name) || command_listed(name, &words[1..], policy));
    if !listed && !open {
        return Err(Blocked::new(format!(
            "command not allowed for this role: {name}"
        )));
    }
    if !listed {
        check_opened_arguments(name, &words[1..], policy, (ctx, directories))?;
    }
    if matches!(name, "cd" | "pushd") {
        directories.change(&words[1..], ctx.home.as_deref());
    }
    Ok(())
}

/// Whether a segment is `multica issue comment add` or `fogon handoff` (which posts one): a call
/// that posts a message the same call may then try to move on.
fn posts_a_comment(words: &[String]) -> bool {
    let multica = words.iter().position(|w| basename(w) == "multica");
    let fogon = words.iter().position(|w| basename(w) == "fogon");
    multica.is_some_and(|at| {
        words[at + 1..]
            .iter()
            .take(3)
            .map(String::as_str)
            .eq(["issue", "comment", "add"])
    }) || fogon.is_some_and(|at| words.get(at + 1).is_some_and(|w| w == "handoff"))
}

/// Whether a segment is a `multica` form that can move an issue or decide how it moves.
fn is_checked_form(words: &[String]) -> bool {
    let at = |i: usize| words.get(i).map(String::as_str);
    words.first().is_some_and(|w| basename(w) == "multica")
        && at(1) == Some("issue")
        && (matches!(at(2), Some("status" | "update" | "create"))
            || (at(2) == Some("metadata") && at(3) == Some("set")))
}

/// FOGO-181 (N7): a call with a checked `multica` form and any environment change is refused, so
/// `HOME` or `XDG_CONFIG_HOME` cannot point the CLI at another profile.
fn check_environment(all_words: &[Option<Vec<String>>], rules: &Rules, policy: &Policy) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    let mut checked = false;
    let mut changes = false;
    for words in all_words.iter().flatten() {
        let (assignments, command) = split_assignments(words, rules);
        changes |= !assignments.is_empty()
            || command.first().is_some_and(|c| {
                matches!(
                    basename(c),
                    "export" | "env" | "set" | "declare" | "typeset" | "unset"
                )
            });
        checked |= is_checked_form(command);
    }
    if checked && changes {
        return Err(Blocked::new("environment change with a status move"));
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
            .enumerate()
            .filter(|(at, _)| !(policy.open_commands && rules.opened.contains(at)))
            .find(|(_, (m, _))| m.is_match(text))
            .map(|(_, (_, reason))| Blocked::new(*reason))
    };
    // When the scan blocks, the patterns on the whole text come first: their reasons win.
    let scan = match scan(&text) {
        Ok(scan) => scan,
        Err(blocked) => return Err(forbidden(&text).unwrap_or(blocked)),
    };
    // The bodies of quoted here-documents are literal text: no pattern applies to them.
    if let Some(blocked) = forbidden(&without_literal_bodies(&text, &scan)) {
        return Err(blocked);
    }
    let all_words: Vec<Option<Vec<String>>> = scan
        .segments
        .iter()
        .map(|segment| shlex_split(&without_redirections(segment, &scan, &text, rules)))
        .collect();
    // S21: the shell removes quotes, so the patterns also run on the words it would see.
    for words in all_words.iter().flatten() {
        if let Some(blocked) = forbidden(&words.join(" ")) {
            return Err(blocked);
        }
    }
    check_paths(&all_words, rules, ctx)?;
    check_environment(&all_words, rules, policy)?;
    let changes_dir = all_words
        .iter()
        .flatten()
        .any(|words| is_directory_change(words, rules));
    for found in rules.redirect.captures_iter(&scan.masked) {
        let (_, operator, target) = redirection(&found, 0, &text, rules);
        check_redirect((operator, target), changes_dir, rules, policy, ctx)?;
    }
    let directory_changes = directory_change_ranges(&all_words, &scan, rules);
    let posts = all_words
        .iter()
        .flatten()
        .any(|words| posts_a_comment(words));
    let mut scope = policy.git_scope.map(|_| Scope::new(ctx));
    let mut directories = Directories::new(ctx);
    for (words, segment) in all_words.into_iter().zip(&scan.segments) {
        let words = words.ok_or_else(|| Blocked::new("unparsable command"))?;
        let (assignments, words) = split_assignments(&words, rules);
        assignments
            .iter()
            .try_for_each(|w| check_assignment(w, rules, policy.open_commands))?;
        let Some(first) = words.first() else { continue };
        let name = basename(first);
        if let Some((_, reason)) = FORBIDDEN_COMMANDS.iter().find(|(c, _)| *c == name) {
            return Err(Blocked::new(*reason));
        }
        // Like `-c`: the interpreter would run the here-document or here-string as code.
        if segment.heredoc && INTERPRETERS.contains(&name) && !policy.open_commands {
            return Err(Blocked::new("inline interpreter"));
        }
        check_listed(words, policy, ctx, &mut directories)?;
        let moved = moved_before(&directory_changes, segment);
        check_command_arguments(
            name,
            &words[1..],
            (policy, ctx, moved),
            posts,
            scope.as_mut(),
        )?;
        if writes_a_file(name, &words[1..]) {
            return Err(Blocked::new("writing through a read-only helper"));
        }
        check_helper(name, &words[1..])?;
    }
    check_expansions(&text, &scan, &directory_changes, policy.open_commands)
}

/// The `<word>` of a reason: the text as written, cut to 60 characters.
fn shown(text: &str) -> String {
    text.chars().take(60).collect()
}

/// The words a glob may start with: after them zsh keeps the literal prefix, so what it generates
/// is a path, never an option, subcommand, ref or refspec (FOGO-30, E2).
const PATH_STARTS: [&str; 6] = ["/", "./", "../", "~/", "$HOME/", "${HOME}/"];

/// E1: only the values the guard knows (`$HOME`, which FOGO-35 resolves, and four numbers).
fn check_parameter(text: &str, range: &Range<usize>, open: bool) -> Check {
    let expansion = &text[range.clone()];
    let bytes = text.as_bytes();
    let next = bytes.get(range.end).copied();
    let continues = next
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'[' | b'{'))
        || (next == Some(b':')
            && bytes
                .get(range.end + 1)
                .is_some_and(u8::is_ascii_alphabetic));
    let known = matches!(expansion, "$HOME" | "${HOME}" | "$?" | "$$" | "$!" | "$#");
    if (known || (open && is_plain_parameter(expansion))) && !continues {
        Ok(())
    } else {
        Err(Blocked::new(format!(
            "variable expansion: {}",
            shown(expansion)
        )))
    }
}

/// E2: a glob only after an explicit path start, read after quote removal.
fn check_glob(text: &str, found: &Expansion, directory_changes: &[Range<usize>]) -> Check {
    let word = shown(&text[found.range.clone()]);
    let prefix = shlex_split(&text[found.range.start..found.at]).and_then(|w| w.into_iter().next());
    if !prefix.is_some_and(|p| PATH_STARTS.iter().any(|start| p.starts_with(start))) {
        return Err(Blocked::new(format!(
            "glob needs a ./ or / prefix, or quotes: {word}"
        )));
    }
    // FOGO-35 resolves a directory change only from a literal operand.
    if directory_changes.iter().any(|r| r.contains(&found.at)) {
        return Err(Blocked::new(format!(
            "directory change through a glob: {word}"
        )));
    }
    Ok(())
}

/// Step 3.8 (FOGO-30): every expansion zsh would perform that the guard does not resolve itself
/// is refused. It runs last, so it only adds refusals.
fn check_expansions(
    text: &str,
    scan: &Scan,
    directory_changes: &[Range<usize>],
    open: bool,
) -> Check {
    for found in &scan.expansions {
        match found.kind {
            ExpansionKind::Parameter => check_parameter(text, &found.range, open)?,
            ExpansionKind::Glob => check_glob(text, found, directory_changes)?,
            // FOGO-35 resolves `~` and `~/...`.
            ExpansionKind::Tilde => {
                let resolved =
                    found.at + 1 >= found.range.end || text.as_bytes()[found.at + 1] == b'/';
                if !resolved {
                    return Err(Blocked::new(format!(
                        "tilde expansion: {}",
                        shown(&text[found.range.clone()])
                    )));
                }
            }
            ExpansionKind::Equals => {
                return Err(Blocked::new(format!(
                    "equals expansion: {}",
                    shown(&text[found.range.clone()])
                )));
            }
        }
    }
    Ok(())
}
