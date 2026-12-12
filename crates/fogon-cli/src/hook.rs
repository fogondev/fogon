//! `fogon hook stop`: the `Stop` hook of `before_done` (S8, T4.2).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use fogon_claude_code::{ScriptResult, StopHookConfig, StopHookIo, run_stop_hook};

/// How long the hook waits for the gateway.
const GATEWAY_TIMEOUT: Duration = Duration::from_secs(30);

/// The hooks Claude Code runs.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum HookCommand {
    /// The `Stop` hook: runs the platform's `before_done` scripts of the run when the agent tries
    /// to finish. Exit 2 with the output on stderr blocks the stop; exit 0 lets the agent stop.
    Stop {
        /// The run's hook configuration (written by the runtime, never by the agent).
        #[arg(long, value_name = "PATH")]
        config: PathBuf,
    },
}

/// Runs the hook the way Claude Code reads it: the event on stdin, exit 2 and one message on
/// stderr to block.
pub(crate) fn run(err: &mut dyn Write, command: HookCommand) -> ExitCode {
    match command {
        HookCommand::Stop { config } => {
            let verdict = run_stop_hook(&config, &mut std::io::stdin().lock(), &SystemStopHookIo);
            if let Some(text) = verdict.message() {
                let _ = writeln!(err, "{text}");
            }
            ExitCode::from(verdict.exit_code())
        }
    }
}

/// The real hook: `sh -c` for the scripts, plain HTTP for the gateway.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SystemStopHookIo;

impl StopHookIo for SystemStopHookIo {
    fn run_script(&self, script: &str, cwd: &Path) -> ScriptResult {
        // Standard error joins standard output, so one stream carries the output.
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("exec 2>&1; {script}"))
            .current_dir(cwd)
            .stdin(Stdio::null())
            .output();
        match output {
            Ok(done) => ScriptResult {
                passed: done.status.success(),
                output: String::from_utf8_lossy(&done.stdout).into_owned(),
            },
            Err(error) => ScriptResult {
                passed: false,
                output: format!("cannot run the script: {}", error.kind()),
            },
        }
    }

    fn running(&self, config: &StopHookConfig) -> Result<(), String> {
        post(config, &serde_json::json!({ "running": true })).map(|_| ())
    }

    fn report(&self, config: &StopHookConfig, passed: bool, output: &str) -> Result<bool, String> {
        post(
            config,
            &serde_json::json!({ "passed": passed, "output": output }),
        )?
        .get("delivered")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| "the gateway answered something unreadable".to_owned())
    }
}

/// One `POST /hooks/before_done` to the run's gateway; its JSON answer.
fn post(config: &StopHookConfig, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    {
        let host_port = config
            .gateway_url
            .strip_prefix("http://")
            .map(|rest| rest.trim_end_matches('/'))
            .filter(|rest| !rest.is_empty() && !rest.contains('/') && !rest.contains('@'))
            .ok_or("the gateway URL must look like http://host:port")?;
        let address = host_port
            .to_socket_addrs()
            .map_err(|error| format!("the gateway cannot be found: {}", error.kind()))?
            .next()
            .ok_or("the gateway has no address")?;
        let mut stream = TcpStream::connect_timeout(&address, GATEWAY_TIMEOUT)
            .map_err(|error| format!("the gateway cannot be reached: {}", error.kind()))?;
        let _ = stream.set_read_timeout(Some(GATEWAY_TIMEOUT));
        let _ = stream.set_write_timeout(Some(GATEWAY_TIMEOUT));
        let body = body.to_string();
        let request = format!(
            "POST /hooks/before_done HTTP/1.1\r\nHost: {host_port}\r\nX-Fogon-Run: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            config.run,
            config.secret,
            body.len()
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("the gateway cannot be written: {}", error.kind()))?;
        let mut raw = Vec::new();
        let _ = stream.take(64 * 1024).read_to_end(&mut raw);
        let text = String::from_utf8_lossy(&raw);
        let (head, answer) = text
            .split_once("\r\n\r\n")
            .ok_or("the gateway answered nothing readable")?;
        if head.split(' ').nth(1) != Some("200") {
            return Err("the gateway refused the report".to_owned());
        }
        serde_json::from_str::<serde_json::Value>(answer)
            .map_err(|_| "the gateway answered something unreadable".to_owned())
    }
}
