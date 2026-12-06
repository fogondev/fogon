//! `fogon memory`: the human reviews and decides what the agents propose to learn (D10, D13).
//!
//! Runs the memory use cases in process (D41). Everything printed that came from a file is shown
//! with hidden and control characters as `<U+XXXX>`, so the human reads what the models will
//! read (CISO F1).

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::memory::application::{Decided, MemoryError, MemoryPort, Preview};
use fogon_core::memory::domain::{
    MemoryRef, Proposal, ProposalId, Reason, RoleId, escape_hidden, unified_diff,
};
use fogon_markdown_memory::MarkdownMemory;

use crate::say;

/// `fogon memory` and its options.
#[derive(Debug, clap::Args)]
pub(crate) struct MemoryArgs {
    /// The memory repo working copy (default: `$FOGON_MEMORY_PATH`, then `$HOME/.fogon/memory`).
    #[arg(long, global = true, value_name = "PATH")]
    memory: Option<PathBuf>,

    #[command(subcommand)]
    command: MemoryCommand,
}

#[derive(Debug, Subcommand)]
enum MemoryCommand {
    /// List the pending proposals, oldest first.
    Proposals {
        /// Only this role's proposals.
        #[arg(long, value_name = "ROLE")]
        role: Option<RoleId>,
    },
    /// Show one proposal and the exact change it would make to the role's `MEMORY.md`.
    Show {
        /// The proposal id.
        id: String,
    },
    /// Apply a proposal to `MEMORY.md` and commit it. Refuses a proposal that breaks a propose
    /// rule or no longer applies, and leaves it pending.
    Approve {
        /// The proposal id.
        id: String,
    },
    /// Delete a proposal and commit the decision with its reason.
    Reject {
        /// The proposal id.
        id: String,
        /// Why (1 to 500 characters).
        #[arg(long)]
        reason: Reason,
    },
    /// Remove an approved entry from a role's `MEMORY.md` and commit it with its reason.
    Forget {
        /// The entry: `role:<role>#<slug>`.
        target: String,
        /// Why (1 to 500 characters).
        #[arg(long)]
        reason: Reason,
    },
}

/// Where the memory repo is: the option, then the environment, then `$HOME/.fogon/memory`.
fn locate(option: Option<PathBuf>, env: Option<PathBuf>, home: Option<&Path>) -> Option<PathBuf> {
    option
        .or(env)
        .or_else(|| home.map(|h| h.join(".fogon").join("memory")))
}

/// Run one `fogon memory` command. Exit code 0 when done, 1 when refused or unknown, 2 on usage.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: MemoryArgs,
    home: Option<&Path>,
) -> ExitCode {
    let env = std::env::var_os("FOGON_MEMORY_PATH").map(PathBuf::from);
    let Some(root) = locate(args.memory, env, home) else {
        say(
            err,
            "error: cannot decide where the memory repo is: pass --memory",
        );
        return ExitCode::from(2);
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() else {
        say(err, "error: the async runtime could not start");
        return ExitCode::FAILURE;
    };
    let memory = MarkdownMemory::new(root);
    match runtime.block_on(command(&memory, args.command, out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            say(err, &format!("error: {}", escape_hidden(&message).0));
            ExitCode::FAILURE
        }
    }
}

fn failed(error: MemoryError) -> String {
    match error {
        MemoryError::Invalid(message) | MemoryError::Backend(message) => message,
    }
}

/// An id typed by the human, parsed before any path is built (CISO N2).
fn parse_id(text: &str) -> Result<ProposalId, String> {
    text.parse()
        .map_err(|_| format!("no pending proposal {text}"))
}

async fn command(
    memory: &dyn MemoryPort,
    command: MemoryCommand,
    out: &mut dyn Write,
) -> Result<(), String> {
    let text = match command {
        MemoryCommand::Proposals { role } => proposals(memory, role.as_ref()).await?,
        MemoryCommand::Show { id } => show(&memory.preview(&parse_id(&id)?).await.map_err(failed)?),
        MemoryCommand::Approve { id } => {
            let id = parse_id(&id)?;
            let decided = memory.approve(&id).await.map_err(failed)?;
            approved(&id, &decided)
        }
        MemoryCommand::Reject { id, reason } => {
            let id = parse_id(&id)?;
            let decided = memory.reject(&id, &reason).await.map_err(failed)?;
            format!("rejected {id} (commit {})", decided.commit)
        }
        MemoryCommand::Forget { target, reason } => {
            let parsed =
                MemoryRef::parse_role(&target).map_err(|_| format!("no entry {target}"))?;
            let decided = memory.forget(&parsed, &reason).await.map_err(failed)?;
            format!("forgot {parsed} (commit {})", decided.commit)
        }
    };
    say(out, &text);
    Ok(())
}

/// One line per proposal, then the files that could not be read.
async fn proposals(memory: &dyn MemoryPort, role: Option<&RoleId>) -> Result<String, String> {
    let inbox = memory.inbox(role).await.map_err(failed)?;
    let mut text = String::new();
    for p in &inbox.pending {
        let _ = writeln!(
            text,
            "{}  {}  {}  {}  {}  {}",
            p.id,
            p.role,
            p.change.kind().as_str(),
            one_line(&p.agent),
            one_line(p.task.as_str()),
            one_line(&p.label()),
        );
    }
    for u in &inbox.unreadable {
        let _ = writeln!(text, "{}: unreadable ({})", u.file, u.reason);
    }
    if text.is_empty() {
        return Ok("no pending proposals".into());
    }
    Ok(escape_hidden(text.trim_end()).0)
}

fn one_line(text: &str) -> String {
    text.replace(['\n', '\t'], " ")
}

fn approved(id: &ProposalId, decided: &Decided) -> String {
    let role = decided
        .role
        .as_ref()
        .map_or_else(String::new, ToString::to_string);
    let kind = decided
        .kind
        .map_or("", fogon_core::memory::domain::ChangeKind::as_str);
    escape_hidden(&format!(
        "approved {id}: {kind} \"{}\" in roles/{role}/MEMORY.md (commit {})",
        one_line(&decided.label),
        decided.commit
    ))
    .0
}

/// The proposal's fields, its reason and the exact diff, escaped as a whole; ends with the
/// hidden-characters warning when anything was escaped.
fn show(preview: &Preview) -> String {
    let Proposal {
        id,
        role,
        change,
        reason,
        agent,
        task,
        created_at,
    } = &preview.proposal;
    let mut text = format!(
        "id: {id}\nrole: {role}\nkind: {}\nagent: {}\ntask: {task}\ncreated: {created_at}\n",
        change.kind().as_str(),
        one_line(agent),
    );
    if let Some(target) = change.target() {
        let _ = writeln!(text, "target: {target}");
    }
    if let Some(title) = change.title() {
        let _ = writeln!(text, "title: {}", one_line(title));
    }
    if let Some(body) = change.body() {
        let _ = write!(text, "body:\n{body}\n");
    }
    let _ = write!(text, "reason:\n{reason}\n\n");
    match &preview.after {
        Ok(after) => {
            text.push_str(&unified_diff(&preview.path, &preview.before, after));
        }
        Err(why) => {
            let _ = writeln!(text, "approval would be refused: {why}");
        }
    }
    let (mut shown, hidden) = escape_hidden(text.trim_end());
    if hidden > 0 {
        let _ = write!(
            shown,
            "\nwarning: {hidden} hidden characters shown as <U+XXXX>"
        );
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_path_comes_from_the_option_then_the_environment_then_home() {
        let home = Path::new("/home/a");
        let (opt, env) = (Some(PathBuf::from("/o")), Some(PathBuf::from("/e")));
        assert_eq!(locate(opt.clone(), env.clone(), Some(home)), opt);
        assert_eq!(locate(None, env.clone(), Some(home)), env);
        assert_eq!(
            locate(None, None, Some(home)),
            Some(PathBuf::from("/home/a/.fogon/memory"))
        );
        assert_eq!(locate(None, None, None), None);
    }

    #[test]
    fn an_invalid_id_is_unknown_and_never_a_path() {
        assert_eq!(
            parse_id("../../etc").unwrap_err(),
            "no pending proposal ../../etc"
        );
    }
}
