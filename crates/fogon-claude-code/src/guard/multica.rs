//! `multica`: only the subcommands the role's `ROLE.md` lists, and never an override flag (FOGO-79).

use fogon_core::factory::domain::GRANTABLE_MULTICA;

use super::policy::Policy;
use super::{Blocked, Check};

/// Flags that point the CLI at another server, profile or workspace.
const OVERRIDES: [&str; 3] = ["--server-url", "--profile", "--workspace-id"];

/// Whether `word` is `flag` or `flag=value`.
fn is_flag(word: &str, flag: &str) -> bool {
    word.strip_prefix(flag)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
}

/// Blocks a `multica` call whose subcommand the role may not run. `args` are the words after
/// `multica`, after quote removal.
pub(super) fn check_multica(args: &[String], policy: &Policy) -> Check {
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
