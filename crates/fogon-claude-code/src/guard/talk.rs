//! The `talk` profile (S9, D145): a conversation turn reads the project and writes nothing. These
//! rules come on top of every rule of the guard and never relax one. Everything not named here is
//! closed: the profile is an allow-list.

use super::arguments::names_option;
use super::{Blocked, Check};

fn closed(what: impl std::fmt::Display) -> Check {
    Err(Blocked::new(format!("talk is read-only: {what}")))
}

/// The tools that write a file.
const WRITING_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The MCP tools a conversation may call: the read tools of the `fogon` server and
/// `propose_ticket`, which only stores a proposal a person must confirm (the gateway's host refuses
/// the rest too). Any other server, or any other tool, is closed.
const MCP_READS: [&str; 3] = [
    "mcp__fogon__recall",
    "mcp__fogon__context_pack",
    "mcp__fogon__propose_ticket",
];

/// The commands a conversation may run: readers only. `uniq` (`uniq IN OUT` writes `OUT`) and
/// `file` (`-C` writes a `.mgc`) are out. A command that writes (`touch`, `mkdir`,
/// `cp`, `mv`, `rm`, `tee`, `sed -i`) is not here, and neither is anything that runs another
/// program (`xargs`, `env`, an interpreter, a build tool).
const COMMANDS: [&str; 25] = [
    "cat", "cd", "cut", "diff", "echo", "false", "find", "grep", "head", "jq", "ls", "printf",
    "pwd", "realpath", "rg", "sort", "stat", "tail", "test", "tr", "true", "wc", "which", "[",
    "git",
];

/// The `git` subcommands that only read the repository that is already there: a subset of what
/// `git_scope: workdir` allows, which is the other half of the check.
const GIT_READS: [&str; 8] = [
    "status",
    "log",
    "show",
    "diff",
    "rev-parse",
    "ls-files",
    "ls-tree",
    "cat-file",
];

/// The only options `git branch` takes in a conversation: it lists, it never creates or deletes.
const BRANCH_LISTING: [&str; 9] = [
    "-a",
    "-r",
    "-v",
    "-vv",
    "--list",
    "--show-current",
    "--all",
    "--remotes",
    "--verbose",
];

/// The `gh` subcommands that read.
const GH_READS: [&str; 8] = [
    "pr view",
    "pr list",
    "pr diff",
    "pr status",
    "pr checks",
    "issue view",
    "issue list",
    "repo view",
];

/// Blocks a tool that writes a file.
pub(super) fn check_tool(tool: &str) -> Check {
    if WRITING_TOOLS.contains(&tool) {
        return closed(format!("{tool} writes files"));
    }
    if tool.starts_with("mcp__") && !MCP_READS.contains(&tool) {
        return closed(format!("{tool} is not a read tool"));
    }
    Ok(())
}

/// A redirection may only go to the void or duplicate a descriptor.
pub(super) fn check_redirect(operator: &str, target: Option<&str>) -> Check {
    let operator = operator.trim_start_matches(|c: char| c.is_ascii_digit());
    let duplicates = !operator.starts_with('&')
        && operator.contains('&')
        && target
            .is_some_and(|t| t == "-" || (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())));
    if target == Some("/dev/null") || duplicates {
        return Ok(());
    }
    closed("no redirection to a file")
}

/// Blocks a command of a conversation that is not a read.
pub(super) fn check_command(name: &str, args: &[String]) -> Check {
    match name {
        "git" => check_git(args),
        "gh" => check_gh(args),
        "find" => check_find(args),
        "rg" if args
            .iter()
            .any(|arg| names_option(arg, "--pre") || names_option(arg, "--hostname-bin")) =>
        {
            closed("rg --pre and --hostname-bin run a program")
        }
        // `sort --out=f`, `--o f` and `-ro f` write a file; `--compress-prog` runs a program.
        "sort" if args.iter().any(|arg| sort_writes(arg)) => {
            closed("sort -o and --output write a file, --compress-program runs a program")
        }
        _ if COMMANDS.contains(&name) => Ok(()),
        _ => closed(format!("command not allowed: {name}")),
    }
}

fn sort_writes(arg: &str) -> bool {
    names_option(arg, "--output")
        || names_option(arg, "--compress-program")
        || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('o'))
}

fn check_find(args: &[String]) -> Check {
    const WRITES: [&str; 10] = [
        "-delete",
        "-exec",
        "-execdir",
        "-ok",
        "-okdir",
        "-fprint",
        "-fprint0",
        "-fprintf",
        "-fls",
        "-prune-delete",
    ];
    match args.iter().find(|arg| WRITES.contains(&arg.as_str())) {
        Some(arg) => closed(format!("find {arg} writes or runs a program")),
        None => Ok(()),
    }
}

fn check_gh(args: &[String]) -> Check {
    let pair = args.get(..2).map(|two| two.join(" "));
    if pair.is_some_and(|pair| GH_READS.contains(&pair.as_str())) {
        return Ok(());
    }
    closed(format!(
        "gh {} is not a read",
        args.iter().take(2).cloned().collect::<Vec<_>>().join(" ")
    ))
}

fn check_git(args: &[String]) -> Check {
    // Only `-C <dir>` and `--no-pager` may come before the subcommand; any other global option
    // can change what git runs.
    let mut i = 0;
    while let Some(arg) = args.get(i).map(String::as_str) {
        match arg {
            "-C" => i += 2,
            "--no-pager" => i += 1,
            _ if arg.starts_with('-') => return closed(format!("git option not allowed: {arg}")),
            _ => break,
        }
    }
    let Some(sub) = args.get(i).map(String::as_str) else {
        return Ok(());
    };
    let rest = &args[i + 1..];
    match sub {
        _ if GIT_READS.contains(&sub) => {
            let runs_a_program = rest.iter().any(|arg| {
                names_option(arg, "--ext-diff") || names_option(arg, "--open-files-in-pager")
            });
            if runs_a_program {
                return closed(format!("git {sub} option runs a program"));
            }
            Ok(())
        }
        "branch"
            if rest
                .iter()
                .all(|arg| BRANCH_LISTING.contains(&arg.as_str())) =>
        {
            Ok(())
        }
        _ => closed(format!("git {sub} is not a read")),
    }
}
