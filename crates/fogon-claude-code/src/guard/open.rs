//! D83: `open_commands`, a role inside its sandbox microVM (D82). The VM is the boundary, so
//! the allow-lists of commands open; what stays is what the VM cannot keep: the files the role
//! must not write, the credentials, and the git and GitHub actions that are the human's.
//!
//! An opened command (one the role's list does not name) may be any program, so each of its
//! arguments that could name a file is checked like a write: a program run this way cannot
//! write a denied file by name. A script or interpreter can still write what its code names;
//! the CI gate and the review are the check for that.

use std::path::{Path, PathBuf};

use super::paths::{Context, check_denied};
use super::policy::Policy;
use super::{Blocked, Check};

/// zsh's special parameters that a lowercase assignment would change: the command search
/// path, the command and function tables, the options, and the arithmetic ones.
const ZSH_SPECIAL: [&str; 16] = [
    "path",
    "cdpath",
    "fpath",
    "manpath",
    "module_path",
    "mailpath",
    "psvar",
    "argv",
    "status",
    "pipestatus",
    "histchars",
    "commands",
    "functions",
    "aliases",
    "builtins",
    "options",
];

/// A shell variable of the command's own: a lowercase name that is no zsh special parameter.
/// Uppercase names stay closed, since those are how programs are found and configured.
pub(super) fn is_local_variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !ZSH_SPECIAL.contains(&name)
}

/// `$name` or `${name}`: a plain read, with no operator, index or indirection.
pub(super) fn is_plain_parameter(expansion: &str) -> bool {
    let name = expansion
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| expansion.strip_prefix('$'));
    name.is_some_and(|name| {
        let mut chars = name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn api_write() -> Check {
    Err(Blocked::new("GitHub API writes are the human's"))
}

/// `gh api` reads only: no method but `GET`, and no field or input (they make it a `POST`).
pub(super) fn check_gh_api_read(args: &[String]) -> Check {
    let mut words = args.iter().skip(1);
    while let Some(arg) = words.next() {
        let arg = arg.as_str();
        let method = match arg {
            "-X" | "--method" => words.next().map(String::as_str),
            _ => arg
                .strip_prefix("--method=")
                .or_else(|| arg.strip_prefix("-X").filter(|m| !m.is_empty())),
        };
        if arg == "-X" || arg == "--method" || method.is_some() {
            if !method.is_some_and(|m| m.eq_ignore_ascii_case("GET")) {
                return api_write();
            }
            continue;
        }
        let field = ["-f", "-F", "--field", "--raw-field", "--input"]
            .iter()
            .any(|option| arg == *option || arg.starts_with(&format!("{option}=")))
            || (arg.starts_with("-f") || arg.starts_with("-F")) && !arg.starts_with("--");
        if field {
            return api_write();
        }
    }
    Ok(())
}

/// The working directories a command's segments may run in, following literal `cd`s.
pub(super) struct Directories {
    start: PathBuf,
    /// `None` once a `cd` went somewhere the guard cannot read.
    current: Option<PathBuf>,
}

impl Directories {
    pub(super) fn new(ctx: &Context) -> Self {
        Self {
            start: ctx.cwd.clone(),
            current: Some(ctx.cwd.clone()),
        }
    }

    /// A `cd` or `pushd` segment's arguments.
    pub(super) fn change(&mut self, args: &[String], home: Option<&str>) {
        let target = match args {
            [dir] if !dir.contains('$') && !dir.starts_with('-') => {
                if let Some(rest) = dir.strip_prefix("~/") {
                    home.map(|home| Path::new(home).join(rest))
                } else if dir.starts_with('~') {
                    None
                } else {
                    Some(PathBuf::from(dir))
                }
            }
            _ => None,
        };
        self.current = match (self.current.take(), target) {
            (Some(current), Some(target)) => Some(current.join(target)),
            _ => None,
        };
    }

    /// The directories to read a relative argument from: where the command started (a `cd` in
    /// a subshell does not last) and where the literal `cd`s led.
    fn candidates(&self) -> Option<Vec<&Path>> {
        let current = self.current.as_deref()?;
        Some(if current == self.start {
            vec![current]
        } else {
            vec![&self.start, current]
        })
    }
}

/// The parts of an argument that could name a file: the value of `--name=value`, of a short
/// option with its value glued on (`-oFILE`) and of an operand like `of=FILE`, else the word
/// itself; never an option alone, a URL or a word with an expansion left for the shell.
fn file_words(arg: &str) -> Vec<&str> {
    let words = if arg.starts_with("--") {
        arg.split_once('=')
            .map_or_else(Vec::new, |(_, value)| vec![value])
    } else if let Some(cluster) = arg.strip_prefix('-') {
        cluster.get(1..).map_or_else(Vec::new, |value| vec![value])
    } else {
        let mut words = vec![arg];
        words.extend(arg.split_once('=').map(|(_, value)| value));
        words
    };
    words
        .into_iter()
        .filter(|word| !word.is_empty() && !word.contains("://") && !word.contains('$'))
        .collect()
}

/// A glob names files under the directory before its first pattern: that directory is what
/// the command reaches (`./*` reaches `.`).
fn without_glob(word: &str) -> String {
    let glob = |part: &str| part.contains(['*', '?', '[']);
    if !glob(word) {
        return word.to_owned();
    }
    let parts: Vec<&str> = word.split('/').take_while(|part| !glob(part)).collect();
    match parts.join("/") {
        prefix if prefix.is_empty() && word.starts_with('/') => "/".to_owned(),
        prefix if prefix.is_empty() => ".".to_owned(),
        prefix => prefix,
    }
}

/// Interpreters and the options whose value is code they run, not a file.
const CODE_OPTIONS: [(&str, &[&str]); 9] = [
    ("python", &["-c"]),
    ("python3", &["-c"]),
    ("node", &["-e", "--eval", "-p", "--print"]),
    ("ruby", &["-e"]),
    ("perl", &["-e", "-E"]),
    ("bash", &["-c"]),
    ("sh", &["-c"]),
    ("zsh", &["-c"]),
    ("deno", &["eval"]),
];

/// The arguments that may name a file: all of them but an interpreter's code.
fn file_arguments<'a>(name: &str, args: &'a [String]) -> Vec<&'a String> {
    let code = CODE_OPTIONS
        .iter()
        .find(|(interpreter, _)| *interpreter == name)
        .map_or(&[][..], |(_, options)| *options);
    let mut out = Vec::new();
    let mut skip = false;
    for arg in args {
        if std::mem::take(&mut skip) {
            continue;
        }
        skip = code.contains(&arg.as_str());
        out.push(arg);
    }
    out
}

/// Every file an opened command names must be one the role may write.
pub(super) fn check_opened_arguments(
    name: &str,
    args: &[String],
    policy: &Policy,
    (ctx, directories): (&Context, &Directories),
) -> Check {
    for word in file_arguments(name, args)
        .into_iter()
        .flat_map(|arg| file_words(arg))
    {
        // A word with whitespace came quoted: the shell expands no glob in it, and it names
        // at most itself, never the directories it could climb to.
        let literal = word.contains(char::is_whitespace);
        let word = if literal {
            word.to_owned()
        } else {
            without_glob(word)
        };
        let word = word.as_str();
        let absolute = word.starts_with('/') || word.starts_with('~');
        let Some(dirs) = directories.candidates() else {
            if absolute {
                check_denied(word, policy, ctx, !literal)?;
                continue;
            }
            return Err(Blocked::new(format!(
                "a file named after a directory change the guard cannot follow: {word}"
            )));
        };
        for dir in dirs {
            let at = Context {
                cwd: dir.to_path_buf(),
                home: ctx.home.clone(),
                reader: ctx.reader.clone(),
            };
            check_denied(word, policy, &at, !literal)?;
        }
    }
    Ok(())
}
