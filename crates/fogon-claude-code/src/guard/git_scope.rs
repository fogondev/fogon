//! `git_scope: workdir` (FOGO-74, behavior 11): `git` reads and writes only inside the role's
//! working directory, runs a short list of subcommands, writes no file through an option and never
//! writes to a remote.
//!
//! The working directory is the session's directory; when that is inside a git checkout (Multica
//! checks repositories out into subdirectories of the run directory), it is the directory that
//! holds the checkout, so a sibling such as `../qa-base` is inside it.

use std::path::{Path, PathBuf};

use super::arguments::names_option;
use super::paths::{Context, realpath};
use super::{Blocked, Check};

/// The subcommands that pass; `worktree` passes with `add`, `list` or `remove` only. `clone` makes
/// the run's own checkout (D70).
const ALLOWED: [&str; 15] = [
    "status",
    "log",
    "show",
    "diff",
    "rev-parse",
    "ls-files",
    "ls-tree",
    "merge-base",
    "cat-file",
    "fetch",
    "checkout",
    "switch",
    "branch",
    "worktree",
    "clone",
];

/// Options through which `clone` writes config, hooks or a link to other objects into the new
/// checkout: it must hold only what the remote serves.
const CLONE_IMPORTS: [&str; 4] = [
    "--template",
    "--config",
    "--reference",
    "--reference-if-able",
];

/// Named so the message is clear: the allow-list refuses them already.
const REMOTE_WRITES: [&str; 9] = [
    "push",
    "send-pack",
    "http-push",
    "subtree",
    "p4",
    "svn",
    "cvsexportcommit",
    "archimport",
    "request-pull",
];

/// Options through which git writes a file to a path of its caller's choice. git accepts any
/// unambiguous abbreviation of a long option, so [`names_option`] reads them as prefixes.
const FILE_OUTPUTS: [&str; 6] = [
    "--output",
    "--output-directory",
    "--prefix",
    "--unsafe-paths",
    "--separate-git-dir",
    "--edit-description",
];

/// `clone` takes only a remote's history, never a local repository the role could have made
/// (AC31), and nothing that brings config, hooks or other objects into the checkout.
fn check_clone<'a>(
    options: impl Iterator<Item = &'a String>,
    mut positionals: impl Iterator<Item = &'a String>,
) -> Check {
    for arg in options {
        let short_c = arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c');
        if short_c || CLONE_IMPORTS.iter().any(|o| names_option(arg, o)) {
            return refuse(format!("git clone option not allowed: {arg}"));
        }
    }
    if positionals
        .next()
        .is_some_and(|url| url.starts_with("https://"))
    {
        Ok(())
    } else {
        refuse("git clone: only an https:// repository")
    }
}

fn refuse(reason: impl Into<String>) -> Check {
    Err(Blocked::new(reason))
}

/// Where the commands of one command line run, as `cd` and `pushd` move them.
pub(super) struct Scope {
    workdir: PathBuf,
    base: PathBuf,
    /// A `cd` or `pushd` earlier on the line left the working directory (or could not be read).
    left: bool,
}

impl Scope {
    pub(super) fn new(ctx: &Context) -> Self {
        let cwd = realpath(&ctx.cwd);
        let home = ctx.home.as_deref().map(|home| realpath(Path::new(home)));
        // A holder of the checkout that is the home directory, or above it, is no run directory.
        let workdir = cwd
            .ancestors()
            .find(|dir| dir.join(".git").exists())
            .and_then(Path::parent)
            .filter(|dir| *dir != Path::new("/") && !home.iter().any(|h| h.starts_with(dir)))
            .map_or_else(|| cwd.clone(), Path::to_path_buf);
        Self {
            workdir,
            base: cwd,
            left: false,
        }
    }

    /// The path a word names, from `base`; `None` when the shell would expand it.
    fn resolve(base: &Path, word: &str) -> Option<PathBuf> {
        if word.contains(['$', '`', '*', '?', '[', '{']) || word.starts_with('~') {
            return None;
        }
        // git percent-decodes a URL and ignores the host of a `file://` URL, so the guard does not
        // try to follow either: a `%` anywhere is refused, and so is every `file:` form but
        // `file:///<absolute path>` (FOGO-86 security review F3, F5).
        if word.contains(['%', '\\']) {
            return None;
        }
        let path = match word.strip_prefix("file:") {
            Some(url) => url
                .strip_prefix("//")
                .filter(|path| path.starts_with('/'))?,
            None => word,
        };
        Some(realpath(&base.join(path)))
    }

    fn enter(&self, base: &Path, word: &str) -> Result<PathBuf, Blocked> {
        Self::resolve(base, word)
            .filter(|dir| dir.starts_with(&self.workdir))
            .ok_or_else(|| Blocked::new(format!("git outside the working directory: {word}")))
    }

    /// Follows a `cd` or `pushd`; `args` are the words after it.
    pub(super) fn change_directory(&mut self, args: &[String]) {
        let target = args.iter().find(|arg| !arg.starts_with('-'));
        match target.map(|word| self.enter(&self.base, word)) {
            Some(Ok(dir)) => self.base = dir,
            _ => self.left = true,
        }
    }

    /// Blocks a `git` command that leaves the scope; `args` are the words after `git`.
    pub(super) fn check_git(&self, args: &[String]) -> Check {
        if self.left {
            return refuse("git after a directory change outside the working directory");
        }
        let mut base = self.base.clone();
        let mut i = 0;
        while let Some(arg) = args.get(i).map(String::as_str) {
            match arg {
                "-C" | "--namespace" => {
                    let value = args.get(i + 1).map_or("", String::as_str);
                    let dir = self.enter(&base, value)?;
                    if arg == "-C" {
                        base = dir;
                    }
                    i += 2;
                }
                _ if arg.starts_with("--namespace=") => {
                    self.enter(&base, &arg["--namespace=".len()..])?;
                    i += 1;
                }
                // `--git-dir` and `--work-tree` are refused for every role (arguments.rs).
                _ if arg.starts_with('-') => i += 1,
                _ => break,
            }
        }
        let Some(sub) = args.get(i).map(String::as_str) else {
            return Ok(());
        };
        let rest = &args[i + 1..];
        if REMOTE_WRITES.contains(&sub) || sub.starts_with("remote-") {
            return refuse(format!("git writes to a remote: {sub}"));
        }
        let worktree = match (sub, rest.first().map(String::as_str)) {
            ("worktree", Some(action @ ("add" | "list" | "remove"))) => Some(action),
            ("worktree", _) => return refuse("git subcommand not allowed: worktree"),
            _ => None,
        };
        if !ALLOWED.contains(&sub) {
            return refuse(format!("git subcommand not allowed for this role: {sub}"));
        }
        let before_terminator = rest.iter().take_while(|arg| *arg != "--");
        for arg in before_terminator.clone() {
            // `-o`, `-oFILE` and `-o` inside a bundle of short options (`-po`, `-ao`): git
            // reads all of them as the file output of `diff` and `log`.
            if arg.starts_with('-') && !arg.starts_with("--") && arg.contains('o')
                || FILE_OUTPUTS.iter().any(|o| names_option(arg, o))
            {
                return refuse(format!("git option writes a file: {arg}"));
            }
        }
        // Every positional word, also after `--` (git takes those as positionals too), is read as
        // a path: a branch, a refspec or a commit resolves inside, a remote path may not.
        let positionals = || {
            let mut dashes = false;
            rest.iter().filter(move |arg| {
                let positional = dashes || !arg.starts_with('-');
                dashes |= *arg == "--";
                positional && *arg != "--"
            })
        };
        match (sub, worktree) {
            ("clone", _) => {
                check_clone(before_terminator, positionals())?;
                for word in positionals().skip(1) {
                    self.enter(&base, word)?;
                }
            }
            ("fetch", _) => {
                for word in positionals() {
                    self.enter(&base, word)?;
                }
            }
            // The first word is the action.
            ("worktree", Some("add" | "remove")) => {
                for word in positionals().skip(1) {
                    self.enter(&base, word)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(workdir: &str) -> Scope {
        Scope {
            workdir: PathBuf::from(workdir),
            base: PathBuf::from(workdir),
            left: false,
        }
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn worktree_needs_a_known_action_and_a_path_inside() {
        let scope = scope("/work/run");
        assert!(scope.check_git(&words("worktree list")).is_ok());
        assert!(scope.check_git(&words("worktree add ../x abc")).is_err());
        assert!(scope.check_git(&words("worktree add x abc")).is_ok());
        assert!(scope.check_git(&words("worktree prune")).is_err());
        assert!(scope.check_git(&words("worktree")).is_err());
    }

    #[test]
    fn clone_lands_inside_and_brings_no_config_or_hooks() {
        let scope = scope("/work/run");
        assert!(
            scope
                .check_git(&words("clone https://github.com/o/r"))
                .is_ok()
        );
        assert!(
            scope
                .check_git(&words("clone https://github.com/o/r r"))
                .is_ok()
        );
        assert!(
            scope
                .check_git(&words("clone https://github.com/o/r ../r"))
                .is_err()
        );
        assert!(scope.check_git(&words("clone /elsewhere/r.git r")).is_err());
        assert!(scope.check_git(&words("clone . r")).is_err());
        assert!(
            scope
                .check_git(&words("clone file:///work/run/x r"))
                .is_err()
        );
        for option in [
            "--template=/t",
            "--template",
            "-c",
            "--config=core.fsmonitor=x",
            "--reference=/r",
            "--reference-if-able",
            "--separate-git-dir=/x",
        ] {
            let line = format!("clone {option} https://github.com/o/r");
            assert!(scope.check_git(&words(&line)).is_err(), "{option}");
        }
    }

    #[test]
    fn a_directory_change_outside_taints_the_line() {
        let mut scope = scope("/work/run");
        scope.change_directory(&words("/elsewhere"));
        assert!(scope.check_git(&words("status")).is_err());
    }
}
