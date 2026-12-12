//! `fogon apply -f <file>` (D139): puts the agents and projects of a file into a workspace of an
//! orchestrator. Thin: the plan and its rules are `fogon-core`'s, the file is `fogon-yaml`'s.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use fogon_core::factory::application::{CredentialStore, DeclError, apply_declared, plan_declared};
use fogon_yaml::{MAX_FILE_BYTES, parse_declared};

use crate::orchestrator::{client, current_thread, failed, usage};
use crate::say;

/// `fogon apply`.
#[derive(Debug, Args)]
pub(crate) struct ApplyArgs {
    /// The file to apply (`fogon export` writes one).
    #[arg(short = 'f', long = "file", value_name = "FILE")]
    file: PathBuf,
    /// Print the plan and change nothing.
    #[arg(long)]
    dry_run: bool,
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// The workspace to apply to; the file names it too and the two must agree. The operator may
    /// name any; anybody else only their own.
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
    args: &ApplyArgs,
    store: &dyn CredentialStore,
) -> ExitCode {
    // What is typed is checked before anything is sent.
    let text = match std::fs::metadata(&args.file) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_FILE_BYTES as u64 => {
            match std::fs::read_to_string(&args.file) {
                Ok(text) => text,
                Err(error) => {
                    return failed(err, &format!("cannot read the file: {}", error.kind()));
                }
            }
        }
        Ok(_) => return failed(err, "the file is not a regular file or is too large"),
        Err(error) => return failed(err, &format!("cannot read the file: {}", error.kind())),
    };
    let declared = match parse_declared(&args.file.display().to_string(), &text) {
        Ok(declared) => declared,
        Err(error) => return usage(err, &error.to_string()),
    };
    if let Some(named) = &args.workspace
        && named != declared.workspace.as_str()
    {
        return usage(
            err,
            &format!(
                "--workspace {named} is not the workspace of the file ({})",
                declared.workspace
            ),
        );
    }
    let client = match client(
        err,
        store,
        &args.orchestrator,
        args.token_stdin,
        Some(declared.workspace.as_str()),
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    let destination = format!("{} (workspace {})", args.orchestrator, declared.workspace);
    runtime.block_on(async {
        let plan = match plan_declared(&declared, &client, &destination).await {
            Ok(plan) => plan,
            Err(error) => return fail(err, &error),
        };
        say(out, plan.render().trim_end());
        if !plan.blockers.is_empty() {
            return ExitCode::FAILURE;
        }
        if args.dry_run || plan.changes.is_empty() {
            return ExitCode::SUCCESS;
        }
        match apply_declared(&declared, &client, &destination).await {
            Ok(report) => {
                say(out, report.render().trim_end());
                match &report.failure {
                    Some(error) => fail(err, error),
                    None => ExitCode::SUCCESS,
                }
            }
            Err(error) => fail(err, &error),
        }
    })
}

fn fail(err: &mut dyn Write, error: &DeclError) -> ExitCode {
    failed(err, &error.to_string())
}
