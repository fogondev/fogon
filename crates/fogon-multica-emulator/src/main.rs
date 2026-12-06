//! The `fogon-multica-emulator` binary: serves a seed on `127.0.0.1` until it is killed.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use fogon_multica_emulator::{Emulator, Seed};

/// A standalone, in-memory Multica for end-to-end verification (D48). Dev and test tool.
///
/// The seed format is described in `.fogon/contracts/multica-emulator.yaml`; see
/// `crates/fogon-multica-emulator/examples/handmade-brigade.json` for an example. The endpoints
/// are those of `.fogon/contracts/multica.yaml`. It binds `127.0.0.1` only and prints one line,
/// `listening on http://127.0.0.1:<port>`, when it is ready.
#[derive(Debug, Parser)]
#[command(name = "fogon-multica-emulator", version)]
struct Args {
    /// The seed file (JSON).
    #[arg(long, value_name = "PATH")]
    seed: PathBuf,

    /// The port to listen on (0 for a free one).
    #[arg(long, value_name = "N", default_value_t = 0)]
    port: u16,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let mut err = std::io::stderr();
    let seed = match Seed::from_file(&args.seed) {
        Ok(seed) => seed,
        Err(errors) => {
            for line in errors.lines() {
                let _ = writeln!(err, "{line}");
            }
            return ExitCode::from(2);
        }
    };
    let emulator = match Emulator::start_on(seed, args.port) {
        Ok(emulator) => emulator,
        Err(error) => {
            let _ = writeln!(
                err,
                "emulator: cannot listen on 127.0.0.1:{}: {}",
                args.port,
                error.kind()
            );
            return ExitCode::FAILURE;
        }
    };
    let mut out = std::io::stdout();
    let _ = writeln!(out, "listening on {}", emulator.url());
    let _ = out.flush();
    loop {
        std::thread::park();
    }
}
