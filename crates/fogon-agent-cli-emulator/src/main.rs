//! The `fogon-agent-cli-emulator` binary: answers as `multica` or `gh`, chosen by `argv[0]`.

use std::process::ExitCode;

use fogon_agent_cli_emulator::{Invocation, run};

fn main() -> ExitCode {
    let argv0 = std::env::args_os()
        .next()
        .map_or_else(String::new, |a| a.to_string_lossy().into_owned());
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    // A caller that clears the environment (a harness that runs `gh` so) cannot pass the variable:
    // then the state is `<dir of argv0>/agent-cli-state.json`, when argv0 is an absolute path.
    let beside = std::path::Path::new(&argv0)
        .parent()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("agent-cli-state.json"))
        .filter(|file| file.is_file())
        .map(|file| file.to_string_lossy().into_owned());
    let inv = Invocation {
        argv0: &argv0,
        args: &args,
        state_path: std::env::var_os("FOGON_AGENT_CLI_STATE")
            .map(|v| v.to_string_lossy().into_owned())
            .or(beside),
        cwd: &cwd,
    };
    ExitCode::from(run(&inv, &mut std::io::stdout(), &mut std::io::stderr()))
}
