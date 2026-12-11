//! Credential locations as paths (FOGO-35): every word of a command, and every path of the read
//! tools, is refused by what file it is, wherever it appears and however it is spelled.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::paths::{Context, automounted, fnmatch, realpath, realpath_limited};
use super::{Blocked, Check};

/// The protected locations below a home, as components.
const LOCATIONS: [&[&str]; 6] = [
    &[".multica"],
    &[".ssh"],
    &[".config", "gh"],
    &[".claude"],
    &[".netrc"],
    &[".fogon"],
];
/// File names of the token files.
/// The run's MCP configuration (`fogon-run-mcp-<run>.json`) holds the run's secret.
/// The run's guard policy (`fogon-run-policy-<run>.json`) is as protected: an agent that could
/// rewrite it would rewrite its own rules.
const TOKENS: [&str; 4] = [
    "claude-oauth-token",
    "github-token",
    "fogon-run-mcp-",
    "fogon-run-policy-",
];
/// Commands whose words never open a file by name: an unknown value in them is skipped.
const EXEMPT: [&str; 9] = [
    "echo", "printf", "test", "[", "true", "false", "kill", "sleep", "wait",
];
/// Relative candidates times directories above which a command is too complex.
const MAX_PAIRS: usize = 100_000;
/// Directory entries read while expanding globs, per tool call.
const MAX_ENTRIES: usize = 200_000;
/// Alternatives of a `Glob` pattern after brace expansion.
const MAX_ALTERNATIVES: usize = 256;

fn credentials() -> Blocked {
    Blocked::new("reading credentials")
}

fn too_complex() -> Blocked {
    Blocked::new("command too complex to check")
}

/// Pure-ASCII case folding of a component: the characters whose Unicode folding is ASCII are
/// replaced, then ASCII is lowercased.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{df}' | '\u{1e9e}' => out.push_str("ss"),
            '\u{17f}' => out.push('s'),
            '\u{212a}' => out.push('k'),
            '\u{fb00}' => out.push_str("ff"),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            '\u{fb03}' => out.push_str("ffi"),
            '\u{fb04}' => out.push_str("ffl"),
            '\u{fb05}' | '\u{fb06}' => out.push_str("st"),
            c => out.push(c.to_ascii_lowercase()),
        }
    }
    out
}

/// The components of a path with `.` and repeated `/` removed and `..` applied.
fn normalize(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            part => out.push(part.to_owned()),
        }
    }
    out
}

fn is_dir_like(comps: &[String], names: &[&str]) -> bool {
    comps.len() >= names.len() && comps.iter().zip(names).all(|(a, b)| a == b)
}

fn has_glob(word: &str) -> bool {
    word.contains(['*', '?']) || word.find('[').is_some_and(|i| word[i..].contains(']'))
}

#[cfg(unix)]
fn identity_of(path: &Path) -> std::io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).map(|meta| (meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity_of(path: &Path) -> std::io::Result<(u64, u64)> {
    fs::metadata(path).map(|_| (0, 0))
}

/// `Ok(None)` when the path does not exist (or a parent is not a directory).
fn id_of(path: &Path) -> Result<Option<(u64, u64)>, Blocked> {
    if automounted(path) {
        return Ok(None);
    }
    match identity_of(path) {
        Ok(id) => Ok(Some(id)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(20) => {
            Ok(None)
        }
        Err(_) => Err(credentials()),
    }
}

/// The protected locations of one tool call.
pub(super) struct Protected<'a> {
    ctx: &'a Context,
    /// The folded components of the context home, raw and resolved.
    homes: Vec<Vec<String>>,
    /// Identity of every existing protected location (`true`) and ancestor (`false`), with the
    /// canonical spelling of its path.
    ids: HashMap<(u64, u64), (Vec<String>, bool)>,
    entries: Cell<usize>,
    entry_cap: usize,
    cache: RefCell<HashMap<String, bool>>,
    /// The directories the last glob expansion matched.
    found: RefCell<Vec<PathBuf>>,
}

impl<'a> Protected<'a> {
    pub(super) fn new(ctx: &'a Context) -> Self {
        Self::with_cap(ctx, MAX_ENTRIES)
    }

    fn with_cap(ctx: &'a Context, entry_cap: usize) -> Self {
        let mut homes: Vec<PathBuf> = Vec::new();
        if let Some(home) = &ctx.home {
            homes.push(PathBuf::from(home));
            homes.push(realpath(Path::new(home)));
        }
        let context_homes = homes
            .iter()
            .map(|h| fold_all(&normalize(&h.to_string_lossy())));
        let context_homes: Vec<Vec<String>> = context_homes.collect();
        // Only `/Users` is listed. `/home` is an autofs automount on macOS and may be a network
        // file system elsewhere: opening it can block for minutes. A home there is covered by
        // the context home (identity) and by the `/home/<name>` text rule.
        let listed = fs::read_dir("/Users").into_iter().flatten().flatten();
        homes.extend(listed.take(1000).map(|entry| entry.path()));
        let mut ids = HashMap::new();
        for home in &homes {
            for location in LOCATIONS {
                let path = location.iter().fold(home.clone(), |p, part| p.join(part));
                if let Ok(Some(id)) = id_of(&path) {
                    ids.insert(id, (fold_all(&normalize(&path.to_string_lossy())), true));
                }
            }
            let config = home.join(".config");
            for path in home.ancestors().skip(1).chain([home.as_path(), &config]) {
                if path == Path::new("/") {
                    continue;
                }
                if let Ok(Some(id)) = id_of(path) {
                    let canon = fold_all(&normalize(&path.to_string_lossy()));
                    ids.entry(id).or_insert((canon, false));
                }
            }
        }
        Self {
            ctx,
            homes: context_homes,
            ids,
            entries: Cell::new(0),
            entry_cap,
            cache: RefCell::new(HashMap::new()),
            found: RefCell::new(Vec::new()),
        }
    }

    /// The text rules of `is_protected` on folded components.
    fn lexical(&self, comps: &[String]) -> bool {
        let comps = if is_dir_like(comps, &["system", "volumes", "data"]) {
            &comps[3..]
        } else {
            comps
        };
        if comps
            .iter()
            .any(|c| TOKENS.iter().any(|token| c.contains(token)))
        {
            return true;
        }
        // The environment of a process holds credentials, and the command line of `claude` may
        // hold the run's MCP configuration (inline, in a sandbox): `/proc/<pid>/environ` and
        // `/proc/<pid>/cmdline` (and the per-thread copies) are never read.
        if comps.first().map(String::as_str) == Some("proc")
            && comps
                .iter()
                .skip(2)
                .any(|c| c == "environ" || c == "cmdline")
        {
            return true;
        }
        let generic = matches!(comps.first().map(String::as_str), Some("users" | "home"));
        let mut home_len = if generic && comps.len() >= 2 { 2 } else { 0 };
        for home in &self.homes {
            if is_dir_like(comps, &home.iter().map(String::as_str).collect::<Vec<_>>()) {
                home_len = home_len.max(home.len());
            }
        }
        // Ancestors, and the homes themselves.
        let top = comps.is_empty() || (generic && comps.len() <= 2);
        let above_home = self
            .homes
            .iter()
            .any(|home| comps.len() <= home.len() && home.starts_with(comps));
        if top || above_home {
            return true;
        }
        if home_len == 0 {
            return false;
        }
        let rest = &comps[home_len..];
        let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
        rest == [".config"] || LOCATIONS.iter().any(|loc| rest.starts_with(loc))
    }

    /// Identity rule: the existing prefix of the path is compared by device and inode.
    fn identity(&self, comps: &[String]) -> Result<bool, Blocked> {
        let mut current = PathBuf::from("/");
        for (i, comp) in comps.iter().enumerate() {
            current.push(comp);
            let Some(id) = id_of(&current)? else {
                return Ok(false);
            };
            let Some((canon, protected)) = self.ids.get(&id) else {
                continue;
            };
            if *protected || i + 1 == comps.len() {
                return Ok(true);
            }
            let mut spelled = canon.clone();
            spelled.extend(comps[i + 1..].iter().map(|c| fold(c)));
            if self.lexical(&spelled) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn is_protected_form(&self, text: &str) -> Result<bool, Blocked> {
        if let Some(known) = self.cache.borrow().get(text) {
            return Ok(*known);
        }
        let comps = normalize(text);
        let result = self.lexical(&fold_all(&comps)) || self.identity(&comps)?;
        self.cache.borrow_mut().insert(text.to_owned(), result);
        Ok(result)
    }

    /// Refuses a path that is a protected location, inside one, or an ancestor of one: lexical
    /// and resolved forms, by identity where the path exists.
    pub(super) fn refuse(&self, path: &Path) -> Check {
        let (real, exceeded) = realpath_limited(path);
        if exceeded {
            return Err(too_complex());
        }
        let forms = [path.to_string_lossy(), real.to_string_lossy()];
        for form in forms {
            if self.is_protected_form(&form)? {
                return Err(credentials());
            }
        }
        Ok(())
    }

    /// Expands a glob against the file system, checking every symlink it reaches.
    fn expand(&self, dir: &Path, comps: &[&str], bash: bool) -> Check {
        let Some((first, rest)) = comps.split_first() else {
            if !automounted(dir) && dir.is_dir() && self.found.borrow().len() < MAX_PAIRS {
                self.found.borrow_mut().push(dir.to_path_buf());
            }
            return Ok(());
        };
        if matches!(*first, "." | "..") || !has_glob(first) {
            // The concrete path reached (a `..` after a matched symlink leaves its target).
            let next = dir.join(first);
            self.refuse(&next)?;
            return self.expand(&next, rest, bash);
        }
        if automounted(dir) || !dir.is_dir() {
            return Ok(());
        }
        let listing = fs::read_dir(dir).map_err(|_| credentials())?;
        let recursive = *first == "**";
        for entry in listing {
            let entry = entry.map_err(|_| credentials())?;
            self.entries.set(self.entries.get() + 1);
            if self.entries.get() > self.entry_cap {
                return Err(too_complex());
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if bash && name.starts_with('.') && !first.starts_with('.') {
                continue;
            }
            let file_type = entry.file_type().map_err(|_| credentials())?;
            let matched = recursive || fnmatch(&name, first);
            let path = dir.join(&name);
            // Every entry a plain component matches is checked as the path it is; `**` reads
            // whole trees, so there only its symlinks are.
            if matched && (!recursive || file_type.is_symlink()) {
                self.refuse(&path)?;
            }
            if recursive && !file_type.is_symlink() && file_type.is_dir() {
                self.expand(&path, comps, bash)?;
            }
            if matched && !recursive && !rest.is_empty() {
                self.expand(&path, rest, bash)?;
            }
        }
        if recursive {
            self.expand(dir, rest, bash)?;
        }
        Ok(())
    }

    /// A path with glob characters: prefix, climb and expansion.
    fn glob(&self, absolute: &str, bash: bool) -> Check {
        if bash && absolute.contains("***") {
            return Err(credentials());
        }
        let comps: Vec<&str> = absolute.split('/').filter(|c| !c.is_empty()).collect();
        let Some(at) = comps.iter().position(|c| has_glob(c)) else {
            return self.refuse(Path::new(absolute));
        };
        let prefix = format!("/{}", comps[..at].join("/"));
        let lexical = PathBuf::from(format!("/{}", normalize(&prefix).join("/")));
        let climb = comps[at..]
            .iter()
            .filter(|c| {
                **c == ".."
                    || (has_glob(c)
                        && if bash {
                            may_match_dot_dot(c)
                        } else {
                            fnmatch("..", c)
                        })
            })
            .count();
        for start in [realpath(&lexical), lexical] {
            let mut up = start;
            for _ in 0..=climb {
                self.refuse(&up)?;
                if !up.pop() {
                    break;
                }
            }
        }
        // A component that names a token file (at least four literal characters: `*` alone can
        // match anything, and the expansion below checks what it finds).
        for comp in comps[at..].iter().filter(|c| has_glob(c)) {
            let folded = fold(comp);
            let literal = folded.replace(['*', '?', '[', ']'], "").len();
            if literal >= 4 && TOKENS.iter().any(|token| fnmatch(token, &folded)) {
                return Err(credentials());
            }
        }
        // A glob path under `/proc/<pid>/` that can name `environ` (or `cmdline`) reads it on the systems that have
        // `/proc`, and is refused on every system.
        let normalized = normalize(&format!("/{}", comps.join("/")));
        if normalized.first().map(String::as_str) == Some("proc")
            && comps.iter().skip(2).any(|c| {
                let folded = fold(c);
                fnmatch("environ", &folded) || fnmatch("cmdline", &folded)
            })
        {
            return Err(credentials());
        }
        self.expand(Path::new(&prefix), &comps[at..], bash)
    }

    fn check_one(&self, text: &str) -> Check {
        if has_glob(text) {
            self.glob(text, true)
        } else {
            self.refuse(Path::new(text))
        }
    }

    /// The `pattern` of the `Glob` tool: brace-expanded, each alternative checked from `base`.
    pub(super) fn check_glob_tool(&self, pattern: &str, base: &str) -> Check {
        let mut alternatives = Vec::new();
        braces(pattern, &mut alternatives)?;
        let home = self.ctx.home.as_deref();
        let base = match expand_word(base, home)? {
            Some(base) => self.ctx.cwd.join(base),
            None => return Err(credentials()),
        };
        for alternative in alternatives {
            let Some(text) = expand_word(&alternative, home)? else {
                return Err(credentials());
            };
            let full = base.join(text);
            let full = full.to_string_lossy();
            if has_glob(&full) {
                self.glob(&full, false)?;
            } else {
                self.refuse(Path::new(&*full))?;
            }
        }
        Ok(())
    }

    /// Every word of every simple command (the words after the assignments) as a path.
    pub(super) fn check_command(&self, segments: &[&[String]]) -> Check {
        let home = self.ctx.home.as_deref();
        let mut bases = vec![self.ctx.cwd.clone()];
        let mut candidates: Vec<String> = Vec::new();
        for words in segments {
            let Some(first) = words.first() else { continue };
            let name = first.rsplit('/').next().unwrap_or(first);
            if follows_links(name, &words[1..]) || name == "popd" {
                return Err(credentials());
            }
            let skip = usize::from(!first.contains('/'));
            for word in &words[skip..] {
                for candidate in candidates_of(word) {
                    match expand_word(&candidate, home)? {
                        Some(text) => candidates.push(text),
                        None if EXEMPT.contains(&name) => {}
                        None => return Err(credentials()),
                    }
                }
            }
            if matches!(name, "cd" | "pushd") {
                self.change_dir(&words[1..], &mut bases)?;
            }
        }
        let set: HashSet<String> = candidates.into_iter().collect();
        // A glob matches what exists now, but the shell expands it after earlier segments ran
        // (`mkdir -p a/b && git -C [a]/[b] diff ../../../.ssh/x`): with a relative `..` word,
        // the matches cannot be known.
        let climbing = |c: &String| c.split('/').any(|part| part == "..");
        if set.iter().any(|c| has_glob(c)) && set.iter().any(|c| !c.starts_with('/') && climbing(c))
        {
            return Err(credentials());
        }
        let mut dirs: HashSet<PathBuf> = bases.iter().cloned().collect();
        for candidate in set.iter().filter(|c| !has_glob(c)) {
            dirs.extend(bases.iter().map(|base| base.join(candidate)));
        }
        // A glob word can be the directory another word is relative to (`git -C f[o]gon`):
        // its matching directories join the others.
        for candidate in set.iter().filter(|c| has_glob(c)) {
            let starts: Vec<String> = if candidate.starts_with('/') {
                vec![candidate.clone()]
            } else {
                let joined = bases.iter().map(|b| b.join(candidate));
                joined.map(|p| p.to_string_lossy().into_owned()).collect()
            };
            for start in starts {
                self.found.borrow_mut().clear();
                self.glob(&start, true)?;
                dirs.extend(self.found.borrow_mut().drain(..));
            }
        }
        let relative = set.iter().filter(|c| !c.starts_with('/')).count();
        if relative.saturating_mul(dirs.len()) > MAX_PAIRS {
            return Err(too_complex());
        }
        for candidate in &set {
            if candidate.starts_with('/') {
                self.check_one(candidate)?;
            } else {
                for dir in &dirs {
                    self.check_one(&dir.join(candidate).to_string_lossy())?;
                }
            }
        }
        Ok(())
    }

    /// Follows a `cd` or `pushd` operand: it becomes another base for relative paths.
    fn change_dir(&self, args: &[String], bases: &mut Vec<PathBuf>) -> Check {
        let operands: Vec<&String> = args
            .iter()
            .filter(|a| !matches!(a.as_str(), "-L" | "-P" | "-q" | "-s" | "-e" | "--"))
            .collect();
        let [operand] = operands[..] else {
            return Err(credentials());
        };
        if operand.starts_with(['-', '+']) {
            return Err(credentials());
        }
        let home = self.ctx.home.as_deref();
        let Some(operand) = expand_word(operand, home)? else {
            return Err(credentials());
        };
        if has_glob(&operand) {
            // The shell may enter any match: the guard cannot name the new base.
            return Err(credentials());
        }
        let mut added: Vec<PathBuf> = bases.iter().map(|base| base.join(&operand)).collect();
        let explicit = operand.starts_with('/')
            || matches!(operand.as_str(), "." | "..")
            || operand.starts_with("./")
            || operand.starts_with("../");
        if let (false, Some(home)) = (explicit, home) {
            // `CDPATH` may contain the home.
            let in_home = Path::new(home).join(&operand);
            self.refuse(&in_home)?;
            added.push(in_home);
        }
        bases.extend(added);
        Ok(())
    }
}

/// Whether a shell glob component can match `..`. The shell matches a leading dot only with a
/// literal dot, so the rest must be able to match one `.`: stars, `?`, `.` or one bracket
/// expression (any, to stay on the safe side). `.x*` or `.files[]` cannot (FOGO-185).
fn may_match_dot_dot(component: &str) -> bool {
    let Some(rest) = component.strip_prefix('.') else {
        return false;
    };
    let rest: String = rest.chars().filter(|&c| c != '*').collect();
    matches!(rest.as_str(), "" | "?" | "." | "\\.")
        || (rest.starts_with('[') && rest.ends_with(']'))
}

fn fold_all(comps: &[String]) -> Vec<String> {
    comps.iter().map(|c| fold(c)).collect()
}

/// Brace expansion (`{a,b}`, nested); an unbalanced `{` stays literal.
fn braces(pattern: &str, out: &mut Vec<String>) -> Check {
    let Some(open) = pattern.find('{') else {
        out.push(pattern.to_owned());
        return check_alternatives(out);
    };
    let mut depth = 0;
    let mut close = None;
    let mut cuts = vec![open];
    for (i, c) in pattern.char_indices().skip_while(|(i, _)| *i < open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            ',' if depth == 1 => cuts.push(i),
            _ => {}
        }
    }
    let Some(close) = close else {
        out.push(pattern.to_owned());
        return check_alternatives(out);
    };
    cuts.push(close);
    for pair in cuts.windows(2) {
        let alternative = &pattern[pair[0] + 1..pair[1]];
        braces(
            &format!("{}{alternative}{}", &pattern[..open], &pattern[close + 1..]),
            out,
        )?;
    }
    Ok(())
}

fn check_alternatives(out: &[String]) -> Check {
    if out.len() > MAX_ALTERNATIVES {
        Err(too_complex())
    } else {
        Ok(())
    }
}

/// The candidates of a word: the word, the pieces and suffixes around `= : , @ < >`, and the
/// attached argument of a short option.
fn candidates_of(word: &str) -> Vec<String> {
    let separators = ['=', ':', ',', '@', '<', '>'];
    let mut out = vec![word.to_owned()];
    let mut starts = vec![0];
    let mut ends = Vec::new();
    for (i, c) in word.char_indices().filter(|(_, c)| separators.contains(c)) {
        ends.push(i);
        starts.push(i + c.len_utf8());
    }
    ends.push(word.len());
    for (start, end) in starts.iter().zip(&ends) {
        out.push(word[*start..*end].to_owned());
    }
    out.extend(starts.iter().skip(1).map(|start| word[*start..].to_owned()));
    let short_option = word.starts_with('-') && !word.starts_with("--");
    let attached = word.find(['/', '~', '.', '$']).map(|at| &word[at..]);
    if let Some(rest) = attached.filter(|rest| short_option && rest.chars().count() > 1) {
        out.push(rest.to_owned());
    }
    out.retain(|c| !c.is_empty());
    out
}

/// Expands `~`, `$HOME` and the special parameters of a candidate. `Ok(None)` is an unknown
/// value (any other variable); an error is a tilde or `$HOME` that cannot be expanded.
fn expand_word(word: &str, home: Option<&str>) -> Result<Option<String>, Blocked> {
    let home = home.map(|h| h.trim_end_matches('/'));
    let mut text = word.to_owned();
    if text.starts_with('~') {
        let rest = &text[1..];
        let Some(home) = home.filter(|_| rest.is_empty() || rest.starts_with('/')) else {
            return Err(credentials());
        };
        text = format!("{home}{rest}");
    }
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let braced = rest.strip_prefix("{HOME}");
        let plain = rest
            .strip_prefix("HOME")
            .filter(|after| !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        if let Some(after) = braced.or(plain) {
            if after.starts_with('[')
                || (after.starts_with(':') && after[1..].starts_with(|c: char| c.is_alphabetic()))
            {
                return Err(credentials());
            }
            out.push_str(home.ok_or_else(credentials)?);
            rest = after;
            continue;
        }
        match rest.chars().next() {
            Some(c) if c.is_ascii_digit() || "?#$!-@*".contains(c) => {
                out.push('0');
                rest = &rest[c.len_utf8()..];
            }
            Some(c) if c.is_alphabetic() || c == '_' || c == '{' => return Ok(None),
            _ => out.push('$'),
        }
    }
    out.push_str(rest);
    Ok(Some(out))
}

/// Options that make a recursive read follow symlinks, or read the files a list names.
fn follows_links(name: &str, args: &[String]) -> bool {
    let short = |letters: &str| {
        args.iter().any(|arg| {
            arg.starts_with('-')
                && !arg.starts_with("--")
                && arg.chars().any(|c| letters.contains(c))
        })
    };
    let long = |full: &str| {
        args.iter().any(|arg| {
            let given = arg.split('=').next().unwrap_or(arg);
            arg.starts_with("--") && given.len() >= 5 && full.starts_with(given)
        })
    };
    let exact = |words: &[&str]| args.iter().any(|arg| words.contains(&arg.as_str()));
    match name {
        "grep" => short("RS") || long("--dereference-recursive"),
        "rg" => short("L") || long("--follow"),
        "find" => exact(&["-L", "-H", "-follow"]),
        "ls" => {
            (short("R") || long("--recursive"))
                && (short("LH") || long("--dereference") || long("--dereference-command-line"))
        }
        "diff" => short("r") || long("--recursive"),
        "gitleaks" => long("--follow-symlinks"),
        "sort" | "wc" => long("--files0-from"),
        "file" => short("f") || long("--files-from"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(home: &str, cwd: &str) -> Context {
        Context {
            cwd: PathBuf::from(cwd),
            home: Some(home.to_owned()),
        }
    }

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    fn command(text: &str, cwd: &str) -> Check {
        let ctx = ctx("/Users/fogon", cwd);
        let words = words(text);
        Protected::new(&ctx).check_command(&[&words])
    }

    fn reason(check: Check) -> Option<String> {
        check.err().map(|b| b.0)
    }

    #[test]
    fn folding_maps_unicode_letters_to_ascii() {
        assert_eq!(fold(".\u{17f}sh"), ".ssh");
        assert_eq!(fold(".\u{df}h"), ".ssh");
        assert_eq!(fold(".\u{fb06}"), ".st");
        assert_eq!(fold("\u{212a}EY"), "key");
    }

    #[test]
    fn lexical_rules_cover_locations_ancestors_and_tokens() {
        let c = ctx("/Users/fogon", "/work");
        let p = Protected::new(&c);
        let lexical = |path: &str| p.lexical(&fold_all(&normalize(path)));
        for path in [
            "/Users/fogon/.SSH/id",
            "/home/agent/.config/gh/hosts.yml",
            "/System/Volumes/Data/Users/fogon/.\u{17f}sh",
            "/",
            "/Users",
            "/Users/fogon",
            "/Users/fogon/.config",
            "/x/y/GitHub-Token",
            "/Users/fogon/a/../.netrc",
        ] {
            assert!(lexical(path), "{path}");
        }
        for path in [
            "/Users/fogon/developments",
            "/work/x",
            "/tmp",
            "/Users/fogon/.st",
        ] {
            assert!(!lexical(path), "{path}");
        }
    }

    #[test]
    fn candidates_cover_pieces_suffixes_and_attached_options() {
        let c = candidates_of("--file=~/.ssh/x");
        assert!(c.contains(&"~/.ssh/x".to_owned()));
        let c = candidates_of("type=bind,source=/a,target=/x");
        assert!(c.contains(&"/a".to_owned()));
        assert!(candidates_of("-rf/Users/x").contains(&"/Users/x".to_owned()));
        assert!(!candidates_of("-d/").contains(&"/".to_owned()));
        assert!(candidates_of("x@y").contains(&"y".to_owned()));
    }

    #[test]
    fn expansion_handles_home_variables_and_unknown_values() {
        let home = Some("/Users/fogon");
        let ok = |w: &str| expand_word(w, home).unwrap_or(None);
        assert_eq!(ok("~/a").as_deref(), Some("/Users/fogon/a"));
        assert_eq!(ok("${HOME}/a").as_deref(), Some("/Users/fogon/a"));
        assert_eq!(ok("a$1$?").as_deref(), Some("a00"));
        assert_eq!(ok("x$"), Some("x$".to_owned()));
        assert_eq!(ok("$PWD/x"), None);
        assert_eq!(ok("${x:h}"), None);
        assert!(expand_word("~fogon/x", home).is_err());
        assert!(expand_word("$HOME:h/x", home).is_err());
        assert!(expand_word("$HOME[1]", home).is_err());
        assert!(expand_word("~/x", None).is_err());
    }

    #[test]
    fn link_following_options_are_refused() {
        let args = |text: &str| words(text);
        assert!(follows_links("grep", &args("-rR x .")));
        assert!(follows_links("grep", &args("--deref x .")));
        assert!(!follows_links("grep", &args("-rn x src -s")));
        assert!(follows_links("ls", &args("-RL")));
        assert!(!follows_links("ls", &args("-R src")));
        assert!(!follows_links("ls", &args("-L")));
        assert!(follows_links("find", &args(". -follow")));
        assert!(follows_links("sort", &args("--files0=f")));
        assert!(follows_links("file", &args("-bf list")));
        assert!(follows_links("diff", &args("--recursive a b")));
    }

    #[test]
    fn braces_expand_and_are_capped() {
        let mut out = Vec::new();
        braces("{a,b{c,d}}/x{", &mut out).unwrap();
        assert_eq!(out, ["a/x{", "bc/x{", "bd/x{"]);
        let many = format!("{{{}}}", vec!["a"; 300].join(","));
        assert!(braces(&many, &mut Vec::new()).is_err());
    }

    #[test]
    fn relative_words_are_resolved_against_directories() {
        let cwd = "/Users/fogon/developments/x";
        assert!(command("cat ../../.ssh/id", cwd).is_err());
        assert!(command("cat README.md", cwd).is_ok());
        assert!(command("ls .*", cwd).is_ok());
        assert!(command("cat ../.*/id", cwd).is_err());
        assert!(command("ls */*/*/*", cwd).is_ok());
        assert!(command("cd .ssh", cwd).is_err());
        assert!(command("cd", cwd).is_err());
        assert_eq!(reason(command("cd x", "/Users/fogon/a/b")).as_deref(), None);
    }

    #[test]
    fn pair_cap_applies() {
        let many = |n: usize| {
            let list: Vec<String> = (0..n).map(|i| format!("d{i}")).collect();
            format!("ls {}", list.join(" "))
        };
        assert_eq!(
            reason(command(&many(400), "/work")).as_deref(),
            Some("command too complex to check")
        );
        assert!(command(&many(200), "/work").is_ok());
    }

    #[test]
    fn glob_expansion_checks_symlinks_and_respects_the_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        fs::create_dir_all(home.join(".ssh")).unwrap();
        fs::write(home.join(".ssh/id"), "k").unwrap();
        let work = home.join("work");
        fs::create_dir_all(work.join("real/deep")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(home.join(".ssh"), work.join("link")).unwrap();
        let c = ctx(&home.to_string_lossy(), &work.to_string_lossy());
        let p = Protected::new(&c);
        let at = |pattern: &str| p.glob(&format!("{}/{pattern}", work.display()), true);
        assert!(at("real/*").is_ok());
        assert!(at("real/**/deep").is_ok());
        #[cfg(unix)]
        {
            assert!(at("l?nk/id").is_err());
            assert!(at("*/id").is_err());
            assert!(at("**/id").is_err());
            assert!(p.check_glob_tool("l*/*", &work.to_string_lossy()).is_err());
            assert!(
                p.check_glob_tool("**/id*", &work.to_string_lossy())
                    .is_err()
            );
        }
        // A tree without symlinks, so the result does not depend on the order of the listing.
        let plain = home.join("plain");
        fs::create_dir_all(plain.join("a")).unwrap();
        fs::create_dir_all(plain.join("b")).unwrap();
        let small = Protected::with_cap(&c, 1);
        assert_eq!(
            reason(small.glob(&format!("{}/*/*", plain.display()), true)).as_deref(),
            Some("command too complex to check")
        );
    }

    #[cfg(unix)]
    #[test]
    fn identity_alone_refuses_aliases_of_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        fs::create_dir_all(home.join(".ssh")).unwrap();
        std::os::unix::fs::symlink(home.join(".ssh"), root.join("alias")).unwrap();
        let c = ctx(&home.to_string_lossy(), "/work");
        let p = Protected::new(&c);
        let comps = normalize(&root.join("alias/probe").to_string_lossy());
        assert!(p.identity(&comps).unwrap());
        let comps = normalize(&root.join("other/probe").to_string_lossy());
        assert!(!p.identity(&comps).unwrap());
    }
}
