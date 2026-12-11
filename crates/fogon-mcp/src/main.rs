//! Fogón memory MCP server for the agents.
//!
//! Composes Brasa (ADR-001) for Fogón: Brasa's tools over stdio for one project and one agent, its
//! SQLite database, and the run's Multica issue as the source of taint and evidence (D66). It
//! never opens a network listener.

mod pack;
mod problems;
mod reflected;
mod serve;
mod server;
mod skill_loaded;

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
    /// Serve the memory tools over stdio (MCP), for one project and one agent.
    Serve(ServeArgs),
    /// Print the context pack of the current run, for the hook Claude Code runs before every
    /// turn (D64). Never fails the turn: a problem is one stderr line and exit 0.
    Pack(ServeArgs),
    /// For the hook Claude Code runs when a turn would end (D71): in a run on an issue ready for the human
    /// whose agent has not reflected yet, keep the turn going once. Never fails the turn.
    Reflected(ServeArgs),
    /// For the `PostToolUse` hook after a `Skill` or `Read` call (D99): record the skill the agent
    /// loaded, so the app can show its perspective. Never fails the turn.
    SkillLoaded(skill_loaded::SkillArgs),
}

/// Identity and locations of one server; they come from the command line, never from tool input.
#[derive(Debug, clap::Args)]
pub(crate) struct ServeArgs {
    /// Project whose memory this server serves: Brasa's space, shared by every session of the
    /// project (harness v2, S2).
    #[arg(long)]
    pub(crate) project: String,
    /// Name of the agent that started this server.
    #[arg(long)]
    pub(crate) agent: String,
    /// Brasa's database; created (mode 0600) when missing. Its directory must exist.
    #[arg(long)]
    pub(crate) db: PathBuf,
    /// The state database where `report_problem` keeps its reports (D103); `fogon permissions
    /// install` sets it. Without it the tool answers that nothing was kept.
    #[arg(long)]
    pub(crate) state_db: Option<PathBuf>,
    /// The agent's policy lets it read text from outside the workspace (`network: true`, D67):
    /// its runs count as tainted. `fogon permissions install` sets it from the agent's policy.
    #[arg(long)]
    pub(crate) network: bool,
    /// Tokens a context pack may use; `fogon permissions install` sets it.
    #[arg(long, default_value_t = 6_000, value_parser = clap::value_parser!(u32).range(100..=100_000))]
    pub(crate) budget: u32,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // Exit 2 from a `UserPromptSubmit` hook blocks the agent's turn: the pack never does.
        Err(error)
            if matches!(
                std::env::args().nth(1).as_deref(),
                Some("pack" | "reflected" | "skill-loaded")
            ) =>
        {
            let first = error.to_string();
            let line = first.lines().next().unwrap_or("bad flags");
            let message = match std::env::args().nth(1).as_deref() {
                Some("pack") => format!("pack: {line}; no context pack this turn"),
                Some("skill-loaded") => format!("skill-loaded: {line}; nothing recorded"),
                _ => format!("reflected: {line}; the turn ends"),
            };
            let _ = writeln!(std::io::stderr(), "fogon-mcp {message}");
            return ExitCode::SUCCESS;
        }
        Err(error) => error.exit(),
    };
    match cli.command {
        Command::Serve(args) => match serve::run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(failure) => {
                // One line on stderr; nothing was written to stdout.
                let _ = writeln!(std::io::stderr(), "fogon-mcp: {}", failure.message());
                ExitCode::from(failure.exit_code())
            }
        },
        Command::Pack(args) => pack::run(&args, &mut std::io::stdin().lock()),
        Command::Reflected(args) => reflected::run(&args, &mut std::io::stdin().lock()),
        Command::SkillLoaded(args) => skill_loaded::run(&args, &mut std::io::stdin().lock()),
    }
}
