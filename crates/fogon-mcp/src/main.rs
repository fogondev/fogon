//! The MCP server of the agent (D122): the work tools and the memory tools, relayed to the
//! runtime's gateway. It holds no state and no credential of the orchestrator: it knows only the
//! gateway's URL and the secret of the run, both in the environment the runtime gave the agent
//! (`FOGON_GATEWAY_URL`, `FOGON_RUN_SECRET`, `FOGON_RUN_ID`). It never opens a listener.

mod gateway;
mod server;
mod tools;

use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use rmcp::ServiceExt;

use crate::gateway::Gateway;
use crate::server::FogonServer;

/// Fogón MCP server for the agents.
#[derive(Debug, Parser)]
#[command(name = "fogon-mcp", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the work and memory tools over stdio (MCP) for the run in the environment.
    Serve,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Serve => match serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                // One line on stderr; nothing was written to stdout.
                let _ = writeln!(std::io::stderr(), "fogon-mcp: {message}");
                ExitCode::FAILURE
            }
        },
    }
}

fn serve() -> Result<(), String> {
    let gateway = Gateway::from_env(&|name| std::env::var(name).ok())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| format!("runtime: {e}"))?;
    runtime.block_on(async {
        let talk = std::env::var("FOGON_TALK").is_ok_and(|v| v.trim() == "1");
        let running = FogonServer::new(gateway, talk)
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| format!("start: {e}"))?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| format!("serve: {e}"))
    })
}
