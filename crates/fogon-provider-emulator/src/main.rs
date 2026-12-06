//! The `fogon-provider-emulator` binary: answers like a provider CLI, from a script.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let code = fogon_provider_emulator::run(
        &args,
        &|name| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    ExitCode::from(code)
}
