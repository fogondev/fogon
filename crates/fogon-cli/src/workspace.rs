//! `fogon workspace`: create and list the workspaces of a remote orchestrator (D140).

use std::io::Write;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use fogon_core::factory::application::CredentialStore;

use crate::orchestrator::{client, current_thread, failed};
use crate::say;

#[derive(Debug, Subcommand)]
pub(crate) enum WorkspaceCommand {
    /// Create a workspace (needs the operator token); one that exists is left as it is.
    ///
    /// A name is 1 to 32 characters of `a-z0-9-` that start with a letter. Then mint its first
    /// admin with `fogon orchestrator token create --workspace <name> --admin`. The token comes
    /// from the keychain entry of `--orchestrator` (`fogon login`), or from one line of stdin with
    /// `--token-stdin`.
    Create(CreateArgs),
    /// List the workspaces the token can see, one per line: all of them for the operator, its own
    /// for any other token.
    Ls(LsArgs),
}

#[derive(Debug, Args)]
pub(crate) struct CreateArgs {
    /// The name of the workspace.
    name: String,
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// Read the operator token from one line of standard input.
    #[arg(long)]
    token_stdin: bool,
}

#[derive(Debug, Args)]
pub(crate) struct LsArgs {
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// Read the token from one line of standard input.
    #[arg(long)]
    token_stdin: bool,
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: WorkspaceCommand,
    store: &dyn CredentialStore,
) -> ExitCode {
    let (url, token_stdin) = match &command {
        WorkspaceCommand::Create(args) => (&args.orchestrator, args.token_stdin),
        WorkspaceCommand::Ls(args) => (&args.orchestrator, args.token_stdin),
    };
    let client = match client(err, store, url, token_stdin, None) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    match command {
        WorkspaceCommand::Create(args) => {
            match runtime.block_on(client.create_workspace(&args.name)) {
                Ok(workspace) => {
                    say(err, &format!("created workspace {}", workspace.name));
                    ExitCode::SUCCESS
                }
                Err(error) => failed(
                    err,
                    &format!(
                        "the orchestrator refused: {error} (creating a workspace needs the operator token)"
                    ),
                ),
            }
        }
        WorkspaceCommand::Ls(_) => match runtime.block_on(client.workspaces()) {
            Ok(workspaces) => {
                for workspace in workspaces {
                    say(out, &workspace.name);
                }
                ExitCode::SUCCESS
            }
            Err(error) => failed(err, &format!("the orchestrator refused: {error}")),
        },
    }
}
