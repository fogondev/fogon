//! Fogón daemon: the local API the CLI and the desktop app will use.
//!
//! Driving adapter (D26). It only parses its arguments until the local API lands.

use clap::Parser;

/// Fogón daemon: the local API the CLI and the desktop app will use.
#[derive(Debug, Parser)]
#[command(name = "fogond", version, about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}
