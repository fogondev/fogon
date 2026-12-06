//! Docker adapter: the `ContainerEngine` port over the `docker` command line (FOGO-59 E14).
//!
//! Fogón talks to the engine only through the `docker` client, with `std::process` and no new
//! dependency. The token reaches the client through its environment, never a command line, and the
//! client gets an allow-listed environment so nothing else secret goes with it.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fogon_core::evals::application::{ContainerEngine, EngineError, EngineStatus};
use fogon_core::evals::domain::{
    CPUS, ContainerSpec, EVAL_MOUNT, MAX_LINE_BYTES, MEMORY, PIDS_LIMIT, TMPFS, TOKEN_ENV,
};
use fogon_core::shared::domain::Secret;

/// How long a probe may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Lines of build output kept for an error message.
const TAIL_LINES: usize = 20;
/// Variables the client needs to find its engine and its configuration; nothing else is passed.
const CLIENT_ENV: [&str; 9] = [
    "PATH",
    "HOME",
    "USER",
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_CONFIG",
    "DOCKER_CERT_PATH",
    "DOCKER_TLS_VERIFY",
    "XDG_RUNTIME_DIR",
];

/// The flags of `docker run` for a spec: exactly E12's, and nothing else.
#[must_use]
pub fn run_args(spec: &ContainerSpec) -> Vec<String> {
    let mut args: Vec<String> = ["run", "--rm", "--init", "--name"].map(String::from).into();
    args.push(spec.name.clone());
    args.push("--user".into());
    args.push(format!("{}:{}", spec.user.0, spec.user.1));
    args.extend(["--read-only", "--tmpfs", TMPFS, "--cap-drop", "ALL"].map(String::from));
    args.extend(["--security-opt", "no-new-privileges"].map(String::from));
    args.extend(
        [
            "--pids-limit",
            PIDS_LIMIT,
            "--memory",
            MEMORY,
            "--cpus",
            CPUS,
        ]
        .map(String::from),
    );
    args.push("--mount".into());
    args.push(format!(
        "type=bind,source={},target={EVAL_MOUNT}",
        spec.run_root
    ));
    args.extend(["--workdir", "/eval/run"].map(String::from));
    for (name, value) in &spec.env {
        args.push("-e".into());
        args.push(format!("{name}={value}"));
    }
    if spec.with_token {
        // By name only: the client reads the value from its own environment.
        args.push("-e".into());
        args.push(TOKEN_ENV.into());
    }
    args.push(spec.image.clone());
    args.extend(spec.args.iter().cloned());
    args
}

/// The `docker` client.
#[derive(Debug, Clone)]
pub struct DockerEngine {
    program: PathBuf,
}

impl Default for DockerEngine {
    fn default() -> Self {
        Self::new("docker")
    }
}

impl DockerEngine {
    /// The client at `program` (a name looked up in `PATH`, or a path).
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    fn command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(&self.program);
        command.args(args).env_clear().stdin(Stdio::null());
        for name in CLIENT_ENV {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
    }

    /// Runs a probe with a timeout; its trimmed stdout when it exits 0.
    fn probe(&self, args: &[&str]) -> Result<String, ProbeError> {
        let mut child = self
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => ProbeError::NotFound,
                _ => ProbeError::Failed,
            })?;
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(Some(_)) | Err(_) => return Err(ProbeError::Failed),
                Ok(None) if started.elapsed() > PROBE_TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ProbeError::Failed);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        let mut text = String::new();
        if let Some(stdout) = child.stdout.take() {
            let mut reader = BufReader::new(stdout);
            let _ = std::io::Read::read_to_string(&mut reader, &mut text);
        }
        Ok(text.trim().to_owned())
    }

    /// Runs `command` with stdout and stderr merged, passing each line on; its exit code and the
    /// last lines.
    fn stream(
        mut command: Command,
        output: &mut dyn FnMut(&str),
    ) -> Result<(i32, Vec<String>), EngineError> {
        let (reader, writer) = std::io::pipe().map_err(|e| EngineError(e.to_string()))?;
        let twin = writer.try_clone().map_err(|e| EngineError(e.to_string()))?;
        command.stdout(writer).stderr(twin);
        let mut child = command
            .spawn()
            .map_err(|e| EngineError(format!("cannot start docker: {e}")))?;
        // The command still holds the write ends: drop them so the reader sees the end.
        drop(command);
        let mut tail: Vec<String> = Vec::new();
        let mut reader = BufReader::new(reader);
        while let Some(line) = read_bounded_line(&mut reader) {
            output(&line);
            tail.push(line);
            if tail.len() > TAIL_LINES {
                tail.remove(0);
            }
        }
        let status = child.wait().map_err(|e| EngineError(e.to_string()))?;
        Ok((status.code().unwrap_or(-1), tail))
    }
}

/// The next line, at most `MAX_LINE_BYTES + 1` bytes of it: the rest of a longer line is read and
/// dropped, so a hostile stream cannot grow the host's memory. A line of exactly that length is
/// what the caller treats as too long. `None` at the end of the stream.
fn read_bounded_line(reader: &mut impl BufRead) -> Option<String> {
    let limit = MAX_LINE_BYTES + 1;
    let mut line: Vec<u8> = Vec::new();
    let mut any = false;
    loop {
        let chunk = reader.fill_buf().ok()?;
        if chunk.is_empty() {
            break;
        }
        any = true;
        let (used, done) = match chunk.iter().position(|b| *b == b'\n') {
            Some(at) => (at + 1, true),
            None => (chunk.len(), false),
        };
        let room = limit.saturating_sub(line.len());
        line.extend_from_slice(&chunk[..used.min(room)]);
        reader.consume(used);
        if done {
            break;
        }
    }
    if !any {
        return None;
    }
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    Some(String::from_utf8_lossy(&line).into_owned())
}

enum ProbeError {
    NotFound,
    Failed,
}

impl ContainerEngine for DockerEngine {
    fn status(&self) -> EngineStatus {
        let version = match self.probe(&["version", "--format", "{{.Server.Version}}"]) {
            Ok(version) if !version.is_empty() => version,
            Err(ProbeError::NotFound) => return EngineStatus::NotFound,
            _ => return EngineStatus::NotRunning,
        };
        let context = self
            .probe(&["context", "show"])
            .unwrap_or_else(|_| "default".to_owned());
        let endpoint = match std::env::var("DOCKER_HOST") {
            Ok(host) if !host.is_empty() => host,
            _ => self
                .probe(&[
                    "context",
                    "inspect",
                    "--format",
                    "{{.Endpoints.docker.Host}}",
                    &context,
                ])
                .unwrap_or_default(),
        };
        EngineStatus::Running {
            server_version: version,
            context,
            endpoint,
        }
    }

    fn image_present(&self, reference: &str) -> Result<bool, EngineError> {
        match self.probe(&["image", "inspect", "--format", "{{.Id}}", reference]) {
            Ok(_) => Ok(true),
            Err(ProbeError::Failed) => Ok(false),
            Err(ProbeError::NotFound) => Err(EngineError("docker not found".to_owned())),
        }
    }

    fn images(&self, repository: &str) -> Result<Vec<String>, EngineError> {
        let listing = self
            .probe(&[
                "image",
                "ls",
                "--format",
                "{{.Repository}}:{{.Tag}}",
                repository,
            ])
            .map_err(|_| EngineError("cannot list images".to_owned()))?;
        Ok(listing.lines().map(str::to_owned).collect())
    }

    fn build(
        &self,
        reference: &str,
        dockerfile: &str,
        context: &str,
        output: &mut dyn FnMut(&str),
    ) -> Result<(), EngineError> {
        let command = self.command(["build", "-f", dockerfile, "-t", reference, context]);
        match Self::stream(command, output)? {
            (0, _) => Ok(()),
            (code, tail) => Err(EngineError(format!(
                "docker build exited {code}:\n{}",
                tail.join("\n")
            ))),
        }
    }

    fn run(
        &self,
        spec: &ContainerSpec,
        token: Option<&Secret>,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, EngineError> {
        let mut command = self.command(run_args(spec));
        if let (true, Some(token)) = (spec.with_token, token) {
            command.env(TOKEN_ENV, token.expose());
        }
        Self::stream(command, output).map(|(code, _)| code)
    }

    fn kill(&self, name: &str) {
        // The container may already be gone (`--rm`): the answer does not matter.
        let _ = self.probe(&["kill", name]);
    }
}
