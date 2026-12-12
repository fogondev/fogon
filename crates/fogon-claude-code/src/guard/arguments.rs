//! Commands that run other commands (FOGO-79): options and subcommands of the granted tools that
//! take a command to run, which the guard cannot follow. `args` are the words after the command,
//! after quote removal.

use super::{Blocked, Check};

fn block(reason: impl Into<String>) -> Check {
    Err(Blocked::new(reason))
}

/// Refuses the arguments of `name` that make it run another command.
pub(super) fn check_arguments(name: &str, args: &[String]) -> Check {
    match name {
        "gh" => check_gh(args),
        "git" => check_git(args),
        "rg" => helper(args, "--pre"),
        "sort" => helper(args, "--compress-program"),
        "trivy" if matches!(args.first().map(String::as_str), Some("plugin" | "module")) => {
            block("scanner plugins run other programs")
        }
        "semgrep" if args.iter().any(|a| a == "install-semgrep-pro") => {
            block("scanner plugins run other programs")
        }
        _ => Ok(()),
    }
}

/// Whether `arg` is the long `option` (`--name`), `--name=value`, a longer option that starts with
/// it, or an abbreviation of it: git and GNU or BSD `sort` accept any unambiguous prefix, so
/// `--upload-pa=cmd` and `--compress-prog=cmd` run `cmd` too (security review B1).
pub(super) fn names_option(arg: &str, option: &str) -> bool {
    let Some(name) = arg.strip_prefix("--") else {
        return false;
    };
    let name = name.split('=').next().unwrap_or("");
    let option = option.trim_start_matches("--");
    !name.is_empty() && (option.starts_with(name) || name.starts_with(option))
}

/// H1: `rg --pre`, `sort --compress-program`.
fn helper(args: &[String], option: &str) -> Check {
    match args.iter().find(|arg| names_option(arg, option)) {
        Some(word) => block(format!("helper option runs another command: {word}")),
        None => Ok(()),
    }
}

/// G1 to G4.
fn check_gh(args: &[String]) -> Check {
    if let Some(first) = args.first()
        && first.starts_with('-')
        && !matches!(first.as_str(), "--help" | "--version")
    {
        return block("gh options before the subcommand");
    }
    let sub = args.first().map(String::as_str);
    let next = args.get(1).map(String::as_str);
    match sub {
        Some("alias" | "extension") => {
            return block("gh aliases and extensions run other commands");
        }
        Some("config") if !matches!(next, Some("get" | "list")) => {
            return block("gh configuration runs other commands");
        }
        Some("browse") => return block("opening a browser runs a configured command"),
        _ => {}
    }
    let web = |arg: &String| {
        arg == "--web"
            || arg.starts_with("--web=")
            || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('w'))
    };
    if args.iter().any(web) {
        return block("opening a browser runs a configured command");
    }
    if sub == Some("repo")
        && matches!(next, Some("clone" | "fork"))
        && let Some(at) = args.iter().position(|a| a == "--")
        && at + 1 < args.len()
    {
        return block("passing options to git through gh");
    }
    Ok(())
}

/// Git options whose value is a command, by prefix.
const GIT_COMMAND_OPTIONS: [&str; 6] = [
    "--exec",
    "--upload-pack",
    "--receive-pack",
    "--extcmd",
    "--open-files-in-pager",
    "--template",
];

/// Git subcommands that run a tool or a given command.
const GIT_RUNNERS: [&str; 7] = [
    "difftool",
    "mergetool",
    "filter-branch",
    "instaweb",
    "web--browse",
    "send-email",
    "daemon",
];

/// A short-option cluster (`-abc`, not `--abc`) containing `letter`.
fn cluster_has(arg: &str, letter: char) -> bool {
    arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letter)
}

/// T1 to T4.
fn check_git(args: &[String]) -> Check {
    // The subcommand: the first word that is not an option or the value of `-C` or `--namespace`.
    let mut sub_at = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if matches!(arg, "-C" | "--namespace") {
            i += 2;
            continue;
        }
        if !arg.starts_with('-') {
            sub_at = Some(i);
            break;
        }
        if arg == "--bare" {
            return block("git option selects another repository: --bare");
        }
        i += 1;
    }
    for arg in args {
        if GIT_COMMAND_OPTIONS.iter().any(|o| names_option(arg, o)) {
            return block(format!("git option runs another command: {arg}"));
        }
        if arg.starts_with("--git-dir") || arg.starts_with("--work-tree") {
            return block(format!("git option selects another repository: {arg}"));
        }
    }
    // `-ccore.hooksPath=x` (the value attached) is `-c`: the pattern of the guard only sees `-c k=v`.
    if args[..sub_at.unwrap_or(args.len())]
        .iter()
        .any(|arg| arg.starts_with("-c") || names_option(arg, "--config-env"))
    {
        return block("changing git configuration");
    }
    let Some(at) = sub_at else { return Ok(()) };
    let sub = args[at].as_str();
    let rest = &args[at + 1..];
    skips_hooks(sub, rest)?;
    if GIT_RUNNERS.contains(&sub)
        || (sub == "submodule" && rest.iter().any(|a| a == "foreach"))
        || (sub == "bisect" && rest.first().map(String::as_str) == Some("run"))
    {
        return block(format!("git command runs another command: {sub}"));
    }
    if sub == "credential" || sub.starts_with("credential-") {
        return block("reading credentials");
    }
    let short = |arg: &String| match sub {
        "rebase" => cluster_has(arg, 'x'),
        "grep" => arg.starts_with("-O"),
        "clone" | "ls-remote" => cluster_has(arg, 'u'),
        _ => false,
    };
    if let Some(word) = rest.iter().find(|arg| short(arg)) {
        return block(format!("git option runs another command: {word}"));
    }
    Ok(())
}

/// The reason the guard gives for every way of skipping the repository's hooks (S8, T4.3).
pub(super) const SKIPS_HOOKS: &str = "skipping the repository's hooks is not allowed";

/// Short options of `sub` that take a value: the rest of their cluster, or the next word, is that
/// value, not more flags (`-m "fix n"` and `-mfix-n` hold no `-n`).
fn short_with_value(sub: &str) -> &'static str {
    match sub {
        "commit" => "mFCct",
        "merge" => "mFsX",
        "push" => "o",
        // Any other subcommand: no short option is read as taking the next word, so a word that
        // looks like an option is always checked (a false block is safer than a skipped hook;
        // `-m` takes no value in rebase or pull, for one).
        _ => "",
    }
}

/// Long options of `sub` whose value may be the next word.
const LONG_WITH_VALUE: [&str; 12] = [
    "--message",
    "--file",
    "--reuse-message",
    "--reedit-message",
    "--template",
    "--author",
    "--date",
    "--cleanup",
    "--fixup",
    "--squash",
    "--trailer",
    "--push-option",
];

/// Blocks `--no-verify` (git accepts any unambiguous abbreviation, so `--no-ver` too) in any git
/// subcommand, and `-n`, alone or in a cluster, in `git commit` and `git am`. Words after `--` are paths, and
/// the value of an option that takes one (a commit message) is not an option.
fn skips_hooks(sub: &str, rest: &[String]) -> Check {
    let takers = short_with_value(sub);
    let mut words = rest.iter();
    while let Some(arg) = words.next() {
        if arg == "--" {
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or("");
            // "no-v" is the shortest prefix that cannot be anything else: fail closed.
            if name.len() >= 4 && "no-verify".starts_with(name) {
                return block(format!("{SKIPS_HOOKS}: {arg}"));
            }
            if LONG_WITH_VALUE.contains(&arg.as_str()) {
                words.next();
            }
            continue;
        }
        let Some(cluster) = arg.strip_prefix('-').filter(|c| !c.is_empty()) else {
            continue;
        };
        for (at, letter) in cluster.char_indices() {
            // `-n` is --no-verify in git commit and git am (a dry run or else elsewhere).
            if matches!(sub, "commit" | "am") && letter == 'n' {
                return block(format!("{SKIPS_HOOKS}: {arg}"));
            }
            if takers.contains(letter) {
                // The value is attached (`-mfix`) or the next word.
                if at + letter.len_utf8() == cluster.len() {
                    words.next();
                }
                break;
            }
            // `-S` and `-u` take an optional, attached value.
            if matches!(letter, 'S' | 'u') {
                break;
            }
        }
    }
    Ok(())
}
