//! `fogon export` (D139): writes the agents and projects of a workspace as a file `fogon apply`
//! takes back as a no-op.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use fogon_core::factory::application::{CredentialStore, export_declared};
use fogon_core::work::domain::WorkspaceName;
use fogon_yaml::{atomic, render_declared};

use crate::orchestrator::{client, current_thread, failed};

/// `fogon export`.
#[derive(Debug, Args)]
pub(crate) struct ExportArgs {
    /// Write the file here instead of standard output.
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// The workspace to export. Without it, the workspace of the token that asks (the operator,
    /// who sees all of them, must name one).
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Read the token from one line of standard input (else it comes from the keychain entry of
    /// `--orchestrator`, see `fogon login`).
    #[arg(long)]
    token_stdin: bool,
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: &ExportArgs,
    store: &dyn CredentialStore,
) -> ExitCode {
    let client = match client(
        err,
        store,
        &args.orchestrator,
        args.token_stdin,
        args.workspace.as_deref(),
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    let exported = runtime.block_on(async {
        let workspace = workspace_of(&client, args.workspace.as_deref()).await?;
        let client = client.with_workspace(workspace.clone());
        export_declared(&workspace, &client)
            .await
            .map_err(|error| format!("the orchestrator refused: {error}"))
    });
    let declared = match exported {
        Ok(declared) => declared,
        Err(message) => return failed(err, &message),
    };
    let text = render_declared(&declared);
    match &args.output {
        None => {
            let _ = out.write_all(text.as_bytes());
            ExitCode::SUCCESS
        }
        Some(path) => match atomic::replace(path, &text, None) {
            Ok(()) => {
                let _ = writeln!(err, "wrote {}", path.display());
                ExitCode::SUCCESS
            }
            Err(_) => failed(err, &format!("cannot write {}", path.display())),
        },
    }
}

/// The workspace to export: the one named, else the only one the token sees.
async fn workspace_of(
    client: &fogon_orchestrator_client::UserClient,
    named: Option<&str>,
) -> Result<WorkspaceName, String> {
    let name = if let Some(name) = named {
        name.to_owned()
    } else {
        let seen = client
            .workspaces()
            .await
            .map_err(|error| error.to_string())?;
        match seen.as_slice() {
            [only] => only.name.clone(),
            _ => return Err("name the workspace to export with --workspace".to_owned()),
        }
    };
    WorkspaceName::new(&name).map_err(|error| error.to_string())
}
