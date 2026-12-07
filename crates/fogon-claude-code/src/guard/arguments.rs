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
    let Some(at) = sub_at else { return Ok(()) };
    let sub = args[at].as_str();
    let rest = &args[at + 1..];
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
