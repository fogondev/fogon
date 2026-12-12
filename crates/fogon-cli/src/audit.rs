//! `fogon audit`: who did what in a workspace of an orchestrator (S3, D140). Thin: the control
//! plane records and the client reads.

use std::io::Write;
use std::process::ExitCode;

use clap::Args;
use fogon_core::factory::application::CredentialStore;
use fogon_core::shared::domain::format_rfc3339;
use fogon_core::work::application::wire::AuditEntryDto;

use crate::orchestrator::{client, current_thread, failed};
use crate::say;

/// Show the audit trail of a workspace, newest first (needs an admin token).
///
/// One line per state-changing request, refused ones included: the time, who (the label of the
/// token), the action, what it acted on and how it ended (`ok`, or `refused` with the status).
/// Reads are not recorded, and neither is a request body or a secret. The operator also sees the
/// operator-level entries (a workspace created) in the `default` view. Exit code 0 when done, 1
/// when it failed, 2 on a usage error.
#[derive(Debug, Args)]
pub(crate) struct AuditArgs {
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// Read this workspace's trail. The operator may name any; anybody else only their own.
    /// Without it, the workspace of the token that asks.
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// The most entries to show (1 to 500; the server's default is 100).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=500))]
    limit: Option<u32>,
    /// Read the token from one line of standard input (else it comes from the keychain entry of
    /// `--orchestrator`, see `fogon login`).
    #[arg(long)]
    token_stdin: bool,
}

/// One line of an entry: time, actor label, action, subject and outcome, tab separated.
fn line(entry: &AuditEntryDto) -> String {
    let at = format_rfc3339(entry.at).unwrap_or_else(|| entry.at.to_string());
    let outcome = match entry.status {
        Some(status) => format!("{} {status}", entry.outcome),
        None => entry.outcome.clone(),
    };
    let subject = if entry.subject.is_empty() {
        "-"
    } else {
        &entry.subject
    };
    format!(
        "{at}\t{}\t{}\t{subject}\t{outcome}",
        entry.actor_label, entry.action
    )
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: &AuditArgs,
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
    match runtime.block_on(client.audit(args.limit)) {
        Ok(entries) => {
            for entry in &entries {
                say(out, &line(entry));
            }
            ExitCode::SUCCESS
        }
        Err(error) => failed(
            err,
            &format!("the orchestrator refused: {error} (the audit needs an admin token)"),
        ),
    }
}
