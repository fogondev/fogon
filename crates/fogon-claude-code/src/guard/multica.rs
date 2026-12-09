//! `multica`: only the subcommands the role's `ROLE.md` lists, and never an override flag (FOGO-79).

use fogon_core::factory::domain::GRANTABLE_MULTICA;

use std::path::Path;

use super::paths::{Context, check_write};
use super::policy::Policy;
use super::{Blocked, Check};

/// Flags that point the CLI at another server, profile or workspace.
const OVERRIDES: [&str; 3] = ["--server-url", "--profile", "--workspace-id"];

/// Whether `word` is `flag` or `flag=value`.
fn is_flag(word: &str, flag: &str) -> bool {
    word.strip_prefix(flag)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
}

/// The destination option of `multica attachment download` (FOGO-74, revision 6, F4). Without it
/// the CLI writes where the guard cannot see, so the command is refused.
const DESTINATION: &str = "--output-dir";

/// `attachment download` writes a file, so its destination must lie inside the role's write globs
/// with no symlink on the way (FOGO-74, revision 6, F4).
fn check_download(args: &[String], policy: &Policy, ctx: &Context, moved: bool) -> Check {
    let mut destinations = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == DESTINATION || word == "-o" {
            destinations.push(words.next().map(String::as_str));
        } else if let Some(value) = word.strip_prefix(&format!("{DESTINATION}=")) {
            destinations.push(Some(value));
        } else if let Some(value) = word.strip_prefix("-o").filter(|_| !word.starts_with("--")) {
            // `-o=dir` and `-odir`: the shorthand of the option; the CLI keeps the last value.
            destinations.push(Some(value.strip_prefix('=').unwrap_or(value)));
        }
    }
    if destinations.is_empty() {
        return Err(Blocked::new(format!(
            "multica attachment download needs {DESTINATION}"
        )));
    }
    // A short cluster with `o` could hide the shorthand of the destination (security review N4).
    if args.iter().any(|w| {
        w.starts_with('-') && !w.starts_with("--") && !w.starts_with("-o") && w.contains('o')
    }) {
        return Err(Blocked::new("multica attachment download option cluster"));
    }
    for destination in destinations {
        let dir = destination.filter(|dir| {
            !dir.is_empty() && !dir.starts_with('~') && !dir.contains(['$', '`', '*', '?', '['])
        });
        let dir = dir.ok_or_else(|| Blocked::new("multica attachment download destination"))?;
        // After a `cd` the relative destination points somewhere the guard did not resolve.
        if moved && !dir.starts_with('/') {
            return Err(Blocked::new(
                "multica attachment download: relative destination after a directory change",
            ));
        }
        check_write(&format!("{}/x", dir.trim_end_matches('/')), policy, ctx)?;
        let mut walked = ctx.cwd.clone();
        for part in Path::new(dir).components() {
            walked.push(part);
            if std::fs::symlink_metadata(&walked).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(Blocked::new(
                    "multica attachment download destination has a symlink",
                ));
            }
        }
    }
    Ok(())
}

/// Blocks a `multica` call whose subcommand the role may not run. `args` are the words after
/// `multica`, after quote removal.
pub(super) fn check_multica(
    args: &[String],
    (policy, ctx, moved): (&Policy, &Context, bool),
    posts: bool,
) -> Check {
    if args
        .iter()
        .any(|word| OVERRIDES.iter().any(|flag| is_flag(word, flag)))
    {
        return Err(Blocked::new(
            "multica: overriding the server, profile or workspace is not allowed",
        ));
    }
    if args
        .iter()
        .any(|word| is_flag(word, "--allow-external-file"))
    {
        return Err(Blocked::new(
            "multica: files outside the working directory are not allowed",
        ));
    }
    // The guard cannot confirm that a file read by the CLI lies inside the role's read globs (FOGO-111).
    if args.first().map(String::as_str) == Some("chat")
        && args.get(1).map(String::as_str) == Some("wakeup")
        && args.iter().any(|word| is_flag(word, "--instruction-file"))
    {
        return Err(Blocked::new(
            "multica: --instruction-file is not allowed; pass --instruction",
        ));
    }
    // The path is the leading words up to the first flag; at most three are read.
    let path: Vec<&str> = args
        .iter()
        .take(3)
        .take_while(|word| !word.starts_with('-'))
        .map(String::as_str)
        .collect();
    // Catalog paths are leaves, so a word after the matched path is an argument, never a subcommand.
    let allowed = policy.multica.iter().any(|entry| {
        GRANTABLE_MULTICA.contains(&entry.as_str()) && {
            let words: Vec<&str> = entry.split(' ').collect();
            path.len() >= words.len() && path[..words.len()] == words[..]
        }
    });
    // `issue pull-requests` is the one catalog path with subcommands (`link`, `unlink` write):
    // only its read form is granted (security review B2).
    if path.starts_with(&["issue", "pull-requests"])
        && let Some(write) = args
            .iter()
            .find(|w| matches!(w.as_str(), "link" | "unlink"))
    {
        return Err(Blocked::new(format!(
            "multica subcommand not allowed for this role: issue pull-requests {write}"
        )));
    }
    if allowed && path.starts_with(&["attachment", "download"]) {
        return check_download(args, policy, ctx, moved);
    }
    if allowed && path.starts_with(&["issue", "status"]) {
        return super::workflow::check_status(args, policy, ctx, posts);
    }
    if allowed && path.starts_with(&["issue", "update"]) {
        return super::workflow::check_update(args, policy, ctx, posts);
    }
    if allowed && path.starts_with(&["issue", "metadata", "set"]) {
        return super::workflow::check_metadata_set(args, policy, ctx);
    }
    if allowed && path.starts_with(&["issue", "create"]) {
        return super::workflow::check_create(args, policy);
    }
    if allowed {
        return Ok(());
    }
    let shown: String = if path.is_empty() {
        "(none)".to_owned()
    } else {
        path.join(" ").chars().take(60).collect()
    };
    Err(Blocked::new(format!(
        "multica subcommand not allowed for this role: {shown}"
    )))
}
