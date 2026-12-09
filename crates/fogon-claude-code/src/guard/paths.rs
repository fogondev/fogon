//! Paths and globs: `~` expansion, `realpath`, `fnmatch` and the write and read checks.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fogon_core::workflow::application::MoveReader;

use super::policy::Policy;
use super::protected::Protected;
use super::{Blocked, Check};

/// Where the tool call runs: the event's directory and the user's home.
pub(super) struct Context {
    pub(super) cwd: PathBuf,
    pub(super) home: Option<String>,
    /// What the workflow rule reads an issue with. Absent: that rule refuses (it cannot decide).
    pub(super) reader: Option<Arc<dyn MoveReader>>,
}

enum Expanded {
    Path(String),
    NoHome,
    OtherUser,
}

fn expand(path: &str, home: Option<&str>) -> Expanded {
    let Some(rest) = path.strip_prefix('~') else {
        return Expanded::Path(path.to_owned());
    };
    if !(rest.is_empty() || rest.starts_with('/')) {
        return Expanded::OtherUser;
    }
    match home {
        Some(home) => Expanded::Path(format!("{}{rest}", home.trim_end_matches('/'))),
        None => Expanded::NoHome,
    }
}

/// Whether the guard must not touch `path` on this platform: on macOS `/home` and `/net` are
/// autofs automounts, and opening them waits on `automountd` for minutes. Such paths are judged
/// by their text only (the lexical rules already cover `/home/<name>`).
pub(super) fn automounted(path: &Path) -> bool {
    automounted_on(path, cfg!(target_os = "macos"))
}

fn automounted_on(path: &Path, macos: bool) -> bool {
    if !macos {
        return false;
    }
    let lowered = path.to_string_lossy().to_ascii_lowercase();
    let parts: Vec<&str> = lowered.split('/').filter(|p| !p.is_empty()).collect();
    let parts = match parts.as_slice() {
        ["system", "volumes", "data", rest @ ..] => rest,
        all => all,
    };
    matches!(parts.first(), Some(&("home" | "net")))
}

/// Like Python's `os.path.realpath`: symlinks are resolved for the part that exists, the rest is
/// normalized lexically.
pub(super) fn realpath(path: &Path) -> PathBuf {
    realpath_limited(path).0
}

/// [`realpath`], and whether it met more than 40 symlinks (it stops following them there).
pub(super) fn realpath_limited(path: &Path) -> (PathBuf, bool) {
    let mut done = PathBuf::from("/");
    let mut pending: Vec<OsString> = Vec::new();
    push_parts(&mut pending, path);
    let mut links = 0;
    let mut exceeded = false;
    while let Some(part) = pending.pop() {
        if part == ".." {
            done.pop();
            continue;
        }
        let next = done.join(&part);
        let is_link = !automounted(&next)
            && fs::symlink_metadata(&next).is_ok_and(|meta| meta.file_type().is_symlink());
        exceeded |= is_link && links >= 40;
        let target = (is_link && links < 40)
            .then(|| fs::read_link(&next).ok())
            .flatten();
        match target {
            Some(target) => {
                links += 1;
                if target.is_absolute() {
                    done = PathBuf::from("/");
                }
                push_parts(&mut pending, &target);
            }
            None => done = next,
        }
    }
    (done, exceeded)
}

/// Pushes the parts of `path` so that popping yields them in order.
fn push_parts(pending: &mut Vec<OsString>, path: &Path) {
    for component in path.components().rev() {
        match component {
            std::path::Component::Normal(name) => pending.push(name.to_owned()),
            std::path::Component::ParentDir => pending.push("..".into()),
            _ => {}
        }
    }
}

fn outside(path: &str) -> Blocked {
    Blocked::new(format!("path outside the workspace: {path}"))
}

/// The path relative to the workspace root, or a block when it leaves it.
fn relative_to_root(path: &str, ctx: &Context) -> Result<String, Blocked> {
    let Expanded::Path(expanded) = expand(path, ctx.home.as_deref()) else {
        return Err(outside(path));
    };
    let full = realpath(&ctx.cwd.join(expanded));
    let root = realpath(&ctx.cwd);
    let rel = full.strip_prefix(&root).map_err(|_| outside(path))?;
    let parts: Vec<_> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    Ok(if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    })
}

/// The path relative to the git checkout that contains it, if any: Multica checks repositories
/// out into subdirectories of the run directory.
fn repo_relative(rel: &str, ctx: &Context) -> Option<String> {
    let parts: Vec<&str> = rel.split('/').collect();
    (1..parts.len())
        .rev()
        .find(|&i| ctx.cwd.join(parts[..i].join("/")).join(".git").exists())
        .map(|i| parts[i..].join("/"))
}

enum Token {
    Lit(char),
    Any,
    Star,
    Class(bool, Vec<(char, char)>),
}

fn tokens(pattern: &str) -> Vec<Token> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '*' => {
                if !matches!(out.last(), Some(Token::Star)) {
                    out.push(Token::Star);
                }
            }
            '?' => out.push(Token::Any),
            '[' => {
                let mut j = i;
                if chars.get(j) == Some(&'!') {
                    j += 1;
                }
                if chars.get(j) == Some(&']') {
                    j += 1;
                }
                while j < chars.len() && chars[j] != ']' {
                    j += 1;
                }
                if j >= chars.len() {
                    out.push(Token::Lit('['));
                    continue;
                }
                let negated = chars[i] == '!';
                let set = &chars[i + usize::from(negated)..j];
                let mut ranges = Vec::new();
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        ranges.push((set[k], set[k + 2]));
                        k += 3;
                    } else {
                        ranges.push((set[k], set[k]));
                        k += 1;
                    }
                }
                out.push(Token::Class(negated, ranges));
                i = j + 1;
            }
            c => out.push(Token::Lit(c)),
        }
    }
    out
}

fn one(token: &Token, c: char) -> bool {
    match token {
        Token::Lit(l) => *l == c,
        Token::Any => true,
        Token::Star => false,
        Token::Class(negated, ranges) => ranges.iter().any(|&(a, b)| a <= c && c <= b) != *negated,
    }
}

/// Python's `fnmatch`: `*` also crosses `/`, case-sensitive.
pub(super) fn fnmatch(path: &str, pattern: &str) -> bool {
    let toks = tokens(pattern);
    let text: Vec<char> = path.chars().collect();
    let (mut t, mut p) = (0, 0);
    let mut backtrack: Option<(usize, usize)> = None;
    while t < text.len() {
        match toks.get(p) {
            Some(Token::Star) => {
                backtrack = Some((p, t));
                p += 1;
            }
            Some(tok) if one(tok, text[t]) => {
                p += 1;
                t += 1;
            }
            _ => match backtrack {
                Some((sp, st)) => {
                    backtrack = Some((sp, st + 1));
                    p = sp + 1;
                    t = st + 1;
                }
                None => return false,
            },
        }
    }
    toks[p..].iter().all(|tok| matches!(tok, Token::Star))
}

fn matches(path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| {
        fnmatch(path, pattern)
            || pattern
                .strip_prefix("**/")
                .is_some_and(|rest| fnmatch(path, rest))
    })
}

/// Blocks a write unless the policy allows it.
pub(super) fn check_write(path: &str, policy: &Policy, ctx: &Context) -> Check {
    let rel = relative_to_root(path, ctx)?;
    // W1: git internals (hooks, `config`, a crafted repository) are never a write target.
    if rel.split('/').any(|part| part.eq_ignore_ascii_case(".git")) {
        return Err(Blocked::new("writing git internals"));
    }
    // W2 (CISO J1 on FOGO-116): Claude Code's project settings and MCP servers. Their hooks,
    // servers, status line and helpers run outside the OS sandbox in the next session.
    let parts: Vec<&str> = rel.split('/').collect();
    let settings = parts
        .iter()
        .any(|part| part.eq_ignore_ascii_case(".claude"))
        || parts
            .last()
            .is_some_and(|name| name.eq_ignore_ascii_case(".mcp.json"));
    if settings {
        return Err(Blocked::new("writing Claude Code settings"));
    }
    let mut candidates = vec![rel.clone()];
    candidates.extend(repo_relative(&rel, ctx));
    if !candidates.iter().any(|c| matches(c, &policy.write)) {
        return Err(Blocked::new(format!("write not allowed: {rel}")));
    }
    if candidates.iter().any(|c| matches(c, &policy.deny_write)) {
        return Err(Blocked::new(format!("write denied for this role: {rel}")));
    }
    Ok(())
}

/// D83: blocks a write an opened command could make by name: git internals, Claude Code's
/// settings, the role's `deny_write`, and a directory that holds a denied path or the
/// workspace itself (a recursive `rm`, `mv` or a copy into it reaches what it holds). The rules
/// are read from the repository the path is in, or from the working directory. Unlike
/// [`check_write`], a path no rule names is allowed, inside the workspace or not: inside its
/// microVM the role may write anywhere else. Without `reach`, only the path itself is checked,
/// not the directories it holds (for a quoted word that may be text).
pub(super) fn check_denied(path: &str, policy: &Policy, ctx: &Context, reach: bool) -> Check {
    let Expanded::Path(expanded) = expand(path, ctx.home.as_deref()) else {
        return Ok(());
    };
    let full = realpath(&ctx.cwd.join(expanded));
    let root = realpath(&ctx.cwd);
    if reach && root.starts_with(&full) && root != full {
        return Err(Blocked::new(format!(
            "write denied for this role: {path} holds the workspace"
        )));
    }
    let parts: Vec<String> = full
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.iter().any(|part| part.eq_ignore_ascii_case(".git")) {
        return Err(Blocked::new("writing git internals"));
    }
    let settings = parts
        .iter()
        .any(|part| part.eq_ignore_ascii_case(".claude"))
        || parts
            .last()
            .is_some_and(|name| name.eq_ignore_ascii_case(".mcp.json"));
    if settings {
        return Err(Blocked::new("writing Claude Code settings"));
    }
    let relative = |base: &Path| {
        full.strip_prefix(base).ok().map(|rel| {
            let rel: Vec<_> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            if rel.is_empty() {
                ".".to_owned()
            } else {
                rel.join("/")
            }
        })
    };
    let repository = full.ancestors().find(|dir| dir.join(".git").exists());
    let candidates: Vec<String> = [repository.and_then(relative), relative(&root)]
        .into_iter()
        .flatten()
        .collect();
    for rel in &candidates {
        if matches(rel, &policy.deny_write) {
            return Err(Blocked::new(format!("write denied for this role: {rel}")));
        }
        let held = policy.deny_write.iter().find(|p| reach && holds(rel, p));
        if let Some(pattern) = held {
            return Err(Blocked::new(format!(
                "write denied for this role: {rel} holds {pattern}"
            )));
        }
    }
    Ok(())
}

/// Whether the directory `rel` (relative, `.` for the root) holds what `pattern` names: its
/// components are a prefix of the pattern's literal ones, before the first wildcard.
fn holds(rel: &str, pattern: &str) -> bool {
    if rel == "." {
        return true;
    }
    let literal: Vec<&str> = pattern
        .split('/')
        .take_while(|part| !part.contains(['*', '?', '[']))
        .collect();
    let rel: Vec<&str> = rel.split('/').collect();
    rel.len() <= literal.len() && rel.iter().zip(&literal).all(|(a, b)| a == b)
}

fn credentials() -> Blocked {
    Blocked::new("reading credentials")
}

/// Blocks a read of credentials, of the home directory or of the agent's `~/.fogon`.
pub(super) fn check_read(path: &str, ctx: &Context, rules: &super::bash::Rules) -> Check {
    if path.is_empty() {
        return Ok(());
    }
    let Expanded::Path(expanded) = expand(path, ctx.home.as_deref()) else {
        return Err(credentials());
    };
    let joined = ctx.cwd.join(expanded);
    Protected::new(ctx).refuse(&joined)?;
    let full = realpath(&joined);
    let text = full.to_string_lossy();
    if rules.credential_paths.iter().any(|re| re.is_match(&text)) || full == Path::new("/") {
        return Err(credentials());
    }
    let homes = ctx.home.iter().flat_map(|home| {
        let raw = PathBuf::from(home);
        [realpath(&raw), raw]
    });
    for home in homes {
        let fogon = home.join(".fogon");
        if full == home || Some(full.as_path()) == home.parent() || full.starts_with(&fogon) {
            return Err(credentials());
        }
    }
    Ok(())
}

/// The `Glob` pattern: its literal prefix goes through the same read check.
pub(super) fn check_glob(
    pattern: &str,
    base: &str,
    ctx: &Context,
    rules: &super::bash::Rules,
) -> Check {
    let prefix = match pattern.find(['*', '?', '[', '{']) {
        Some(at) => pattern[..at]
            .rfind('/')
            .map_or("", |slash| &pattern[..=slash]),
        None => pattern,
    };
    if !prefix.is_empty() {
        if prefix.starts_with('/') || prefix.starts_with('~') || base.is_empty() {
            check_read(prefix, ctx, rules)?;
        } else {
            check_read(&format!("{base}/{prefix}"), ctx, rules)?;
        }
    }
    Protected::new(ctx).check_glob_tool(pattern, base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automounted_locations_are_recognised_on_macos_only() {
        for path in [
            "/home",
            "/home/agent/.ssh",
            "/HOME/x",
            "/net/host",
            "/System/Volumes/Data/home/agent",
        ] {
            assert!(automounted_on(Path::new(path), true), "{path}");
            assert!(!automounted_on(Path::new(path), false), "{path}");
        }
        for path in [
            "/",
            "/Users/fogon",
            "/homework",
            "/tmp/home",
            "/System/Volumes/Data/Users",
        ] {
            assert!(!automounted_on(Path::new(path), true), "{path}");
        }
    }

    #[test]
    fn a_path_under_an_automount_is_never_touched() {
        // `/home/<name>` stays refused by its text, without a single file system call.
        let (real, exceeded) = realpath_limited(Path::new("/home/agent/../agent/x"));
        assert!(!exceeded);
        assert!(real.starts_with("/home") || !cfg!(target_os = "macos"));
    }
}
