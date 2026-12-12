//! `fogon ticket`: the tickets of a workspace and of its projects, from an orchestrator (S5, D142,
//! T7.1). Thin, like `fogon agent`: the rules live in the control plane and the client carries
//! them. A workspace ticket (`ACME-N`) is the inbox, an epic or a plan; a project ticket
//! (`CHK-N`) is code work, and may be a child of a workspace ticket.

use std::io::Write;
use std::process::ExitCode;

use clap::{ArgGroup, Args, Subcommand};
use fogon_core::factory::application::CredentialStore;
use fogon_core::work::application::{
    CreateTicket, CreateWorkspaceTicket, WorkError, WorkspaceTicketView,
};
use fogon_core::work::domain::{Origin, Ticket, TicketKey, TicketStatus};
use fogon_orchestrator_client::UserClient;

use crate::orchestrator::{client, current_thread, failed, usage};
use crate::say;

#[derive(Debug, Subcommand)]
pub(crate) enum TicketCommand {
    /// List tickets, newest first: `--workspace` the workspace's own (the inbox, with each
    /// parent's children and its derived state) or `--project` a project's.
    Ls(LsArgs),
    /// Create a ticket in the backlog: `--workspace` one of the workspace itself (no code run,
    /// ever; the workspace needs a key prefix, see `fogon workspace key-prefix`), or `--project`
    /// one of a project, optionally the child of a workspace ticket with `--parent`.
    Create(CreateArgs),
}

/// Where to connect, and whose tickets.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("scope").required(true).args(["workspace", "project"])))]
pub(crate) struct Scope {
    /// The workspace's own tickets. With a name it works in that workspace (the operator may name
    /// any; anybody else only their own); without, in the workspace of the token.
    #[arg(long, value_name = "WORKSPACE", num_args = 0..=1, default_missing_value = "")]
    workspace: Option<String>,
    /// A project's tickets.
    #[arg(long, value_name = "PROJECT")]
    project: Option<String>,
    /// Work in this workspace when `--project` is used; the token's own without it.
    #[arg(long = "in", value_name = "WORKSPACE", conflicts_with = "workspace")]
    within: Option<String>,
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// Read the token from one line of standard input (else it comes from the keychain entry of
    /// `--orchestrator`, see `fogon login`).
    #[arg(long)]
    token_stdin: bool,
}

#[derive(Debug, Args)]
pub(crate) struct LsArgs {
    /// Only tickets in this state (the derived one for a parent).
    #[arg(long, value_name = "STATUS")]
    status: Option<String>,
    /// The most tickets to list.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=500))]
    limit: u32,
    #[command(flatten)]
    scope: Scope,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArgs {
    /// The title (its first line).
    #[arg(long)]
    title: String,
    /// What to do and why.
    #[arg(long, default_value = "")]
    description: String,
    /// Make a project ticket the child of this workspace ticket (`ACME-3`); two levels only.
    #[arg(long, value_name = "KEY", requires = "project")]
    parent: Option<String>,
    #[command(flatten)]
    scope: Scope,
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: TicketCommand,
    store: &dyn CredentialStore,
) -> ExitCode {
    let scope = match &command {
        TicketCommand::Ls(args) => &args.scope,
        TicketCommand::Create(args) => &args.scope,
    };
    let workspace = scope
        .workspace
        .as_deref()
        .or(scope.within.as_deref())
        .filter(|name| !name.is_empty());
    let client = match client(
        err,
        store,
        &scope.orchestrator,
        scope.token_stdin,
        workspace,
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    runtime.block_on(execute(out, err, &client, command))
}

fn refused(err: &mut dyn Write, error: &WorkError) -> ExitCode {
    failed(err, &format!("the orchestrator refused: {error}"))
}

async fn execute(
    out: &mut dyn Write,
    err: &mut dyn Write,
    client: &UserClient,
    command: TicketCommand,
) -> ExitCode {
    match command {
        TicketCommand::Ls(args) => {
            let status = match args
                .status
                .as_deref()
                .map(str::parse::<TicketStatus>)
                .transpose()
            {
                Ok(status) => status,
                Err(error) => return usage(err, &format!("--status: {error}")),
            };
            if let Some(project) = &args.scope.project {
                match client.tickets(project, status, args.limit).await {
                    Ok(tickets) => {
                        for ticket in &tickets {
                            say(out, &ticket_line(ticket));
                        }
                        ExitCode::SUCCESS
                    }
                    Err(error) => refused(err, &error),
                }
            } else {
                match client.workspace_tickets(status, args.limit).await {
                    Ok(tickets) => {
                        for view in &tickets {
                            print_parent(out, view);
                        }
                        ExitCode::SUCCESS
                    }
                    Err(error) => refused(err, &error),
                }
            }
        }
        TicketCommand::Create(args) => create(err, out, client, args).await,
    }
}

async fn create(
    err: &mut dyn Write,
    out: &mut dyn Write,
    client: &UserClient,
    args: CreateArgs,
) -> ExitCode {
    if let Some(project) = args.scope.project {
        let parent = match args
            .parent
            .as_deref()
            .map(str::parse::<TicketKey>)
            .transpose()
        {
            Ok(parent) => parent,
            Err(error) => return usage(err, &format!("--parent: {error}")),
        };
        let made = client
            .create_ticket_under(
                &CreateTicket {
                    project,
                    title: args.title,
                    description: args.description,
                    origin: Origin::Cli,
                    send_to_work: false,
                },
                parent.as_ref(),
            )
            .await;
        match made {
            Ok(posted) => {
                say(out, &ticket_line(&posted.ticket));
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        }
    } else {
        let made = client
            .create_workspace_ticket(&CreateWorkspaceTicket {
                title: args.title,
                description: args.description,
                origin: Origin::Cli,
            })
            .await;
        match made {
            Ok(view) => {
                print_parent(out, &view);
                ExitCode::SUCCESS
            }
            Err(error @ WorkError::Conflict(_)) => failed(
                err,
                &format!(
                    "the orchestrator refused: {error} (a workspace needs a ticket key prefix: \
                     fogon workspace key-prefix)"
                ),
            ),
            Err(error) => refused(err, &error),
        }
    }
}

fn ticket_line(ticket: &Ticket) -> String {
    format!(
        "{:<10} {:<12} {}{}",
        ticket.key,
        ticket.status.as_str(),
        ticket.title,
        ticket
            .parent
            .as_ref()
            .map_or_else(String::new, |parent| format!("  (child of {parent})"))
    )
}

fn print_parent(out: &mut dyn Write, view: &WorkspaceTicketView) {
    say(
        out,
        &format!(
            "{:<10} {:<12} {}{}",
            view.ticket.key,
            view.status.as_str(),
            view.ticket.title,
            if view.children.is_empty() {
                String::new()
            } else {
                format!("  ({} children)", view.children.len())
            }
        ),
    );
    for child in &view.children {
        say(
            out,
            &format!(
                "  {:<10} {:<12} {}  [{}]",
                child.key,
                child.status.as_str(),
                child.title,
                child.project
            ),
        );
    }
}
