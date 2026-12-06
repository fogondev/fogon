//! Fogón memory MCP server for the agents.
//!
//! Driving adapter of the memory context (D9), built on `rmcp`. `fogon-mcp serve` speaks MCP
//! over stdio for one role and one agent; it never opens a network listener.

mod serve;
mod server;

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
    /// Role whose memory this server reads (for example `architect`).
    #[arg(long)]
    pub(crate) role: String,
    /// Name of the agent that started this server.
    #[arg(long)]
    pub(crate) agent: String,
    /// The memory repo working copy.
    #[arg(long)]
    pub(crate) memory: PathBuf,
    /// The agent's task checkout; its `.fogon/` is the project memory. Defaults to the current directory.
    #[arg(long)]
    pub(crate) project_dir: Option<PathBuf>,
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
