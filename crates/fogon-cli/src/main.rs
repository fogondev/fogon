//! Fogón command line: init, sync, doctor and login.
//!
//! Driving adapter. In the MVP it runs the use cases of `fogon-core` in process (D41).

use clap::Parser;

/// Fogón command line: init, sync, doctor and login.
#[derive(Debug, Parser)]
#[command(name = "fogon", version, about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}
