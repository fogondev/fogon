//! Fogón memory MCP server for the agents.
//!
//! Composes Brasa (ADR-001) for Fogón: Brasa's tools over stdio for one role and one agent, its
//! SQLite database, and the run's Multica issue as the source of taint and evidence (D66). It
//! never opens a network listener.

mod serve;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Fogón memory MCP server for the agents.
#[derive(Debug, Parser)]
#[command(name = "fogon-mcp", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the memory tools over stdio (MCP), for one role and one agent.
    Serve(ServeArgs),
}

/// Identity and locations of one server; they come from the command line, never from tool input.
#[derive(Debug, clap::Args)]
pub(crate) struct ServeArgs {
    /// Role whose memory this server serves (for example `architect`): Brasa's profile.
    #[arg(long)]
    pub(crate) role: String,
    /// Name of the agent that started this server.
    #[arg(long)]
    pub(crate) agent: String,
    /// Brasa's database; created (mode 0600) when missing. Its directory must exist.
    #[arg(long)]
    pub(crate) db: PathBuf,
    /// The memory world the brigade shares.
    #[arg(long, default_value = "default")]
    pub(crate) space: String,
    /// A role whose agents can read text from outside the workspace (D67); repeat for each.
    /// `fogon permissions install` derives them from the installed role packs.
    #[arg(long = "outside-role")]
    pub(crate) outside_roles: Vec<String>,
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Serve(args) => match serve::run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(failure) => {
                // One line on stderr; nothing was written to stdout.
                let _ = writeln!(std::io::stderr(), "fogon-mcp: {}", failure.message());
                ExitCode::from(failure.exit_code())
            }
        },
    }
}
