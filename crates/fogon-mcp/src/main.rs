//! Fogón memory MCP server for the agents.
//!
//! Driving adapter of the memory context (D9), built on `rmcp`. It only parses its arguments until its first task.

use clap::Parser;

/// Fogón memory MCP server for the agents.
#[derive(Debug, Parser)]
#[command(name = "fogon-mcp", version, about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}
