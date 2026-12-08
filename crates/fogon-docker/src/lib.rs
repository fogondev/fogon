//! Docker adapter: the `ContainerEngine` port over the `docker` command line (FOGO-59 E14).
//!
//! Fogón talks to the engine only through the `docker` client, with `std::process` and no new
//! dependency. The token reaches the client through its environment, never a command line, and the
//! client gets an allow-listed environment so nothing else secret goes with it.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fogon_core::evals::application::{
    ClientSignal, ContainerEngine, EngineError, EngineStatus, ImageInfo,
};
use fogon_core::evals::domain::{
    CPUS, ContainerSpec, EVAL_MOUNT, MAX_LINE_BYTES, MEMORY, PIDS_LIMIT, TMPFS, TOKEN_ENV,
    is_cli_version, is_content_id,
};

/// The image label that names the Claude Code version the image was built with.
const CLI_VERSION_LABEL: &str = "dev.fogon.claude-code-version";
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

/// The `docker run` client processes under way, by container name. The `Child` is behind a lock
/// shared by the code that waits for it and the code that signals it, so a signal is only ever
/// sent to a process that has not been reaped (its pid cannot belong to anyone else yet).
type Clients = Arc<Mutex<BTreeMap<String, Arc<Mutex<Child>>>>>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `docker` client.
#[derive(Debug, Clone)]
pub struct DockerEngine {
    program: PathBuf,
    clients: Clients,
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
            clients: Clients::default(),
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
    /// last lines. With `track`, the client is findable by [`DockerEngine::stop_client`] under that
    /// name while it runs.
    fn stream(
        &self,
        mut command: Command,
        output: &mut dyn FnMut(&str),
        track: Option<&str>,
    ) -> Result<(i32, Vec<String>), EngineError> {
        let (reader, writer) = std::io::pipe().map_err(|e| EngineError(e.to_string()))?;
        let twin = writer.try_clone().map_err(|e| EngineError(e.to_string()))?;
        command.stdout(writer).stderr(twin);
        let child = command
            .spawn()
            .map_err(|e| EngineError(format!("cannot start docker: {e}")))?;
        // The command still holds the write ends: drop them so the reader sees the end.
        drop(command);
        let child = Arc::new(Mutex::new(child));
        if let Some(name) = track {
            locked(&self.clients).insert(name.to_owned(), Arc::clone(&child));
        }
        let mut tail: Vec<String> = Vec::new();
        let mut reader = BufReader::new(reader);
        while let Some(line) = read_bounded_line(&mut reader) {
            output(&line);
            tail.push(line);
            if tail.len() > TAIL_LINES {
                tail.remove(0);
            }
        }
        // Poll instead of blocking in `wait`, so the lock is free for a signal in between.
        let status = loop {
            let polled = locked(&child).try_wait();
            match polled {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => break Err(EngineError(e.to_string())),
            }
        };
        if let Some(name) = track {
            locked(&self.clients).remove(name);
        }
        Ok((status?.code().unwrap_or(-1), tail))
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

    fn image_info(&self, reference: &str) -> Result<ImageInfo, EngineError> {
        let format = format!("{{{{.Id}}}} {{{{index .Config.Labels \"{CLI_VERSION_LABEL}\"}}}}");
        let answer = self
            .probe(&["image", "inspect", "--format", &format, reference])
            .map_err(|_| EngineError("cannot inspect the image".to_owned()))?;
        let mut words = answer.split(' ');
        let id = words.next().unwrap_or_default();
        if !is_content_id(id) {
            return Err(EngineError(
                "the image id is not a sha256 content id".to_owned(),
            ));
        }
        let label = words.next().unwrap_or_default();
        Ok(ImageInfo {
            id: id.to_owned(),
            claude_code_version: (words.next().is_none() && is_cli_version(label))
                .then(|| label.to_owned()),
        })
    }

    fn running(&self, prefix: &str) -> Result<Vec<String>, EngineError> {
        // The filter is a regular expression: the prefix is matched again here, as text.
        let filter = format!("name=^{prefix}");
        let listing = self
            .probe(&["ps", "--filter", &filter, "--format", "{{.Names}}"])
            .map_err(|_| EngineError("cannot list containers".to_owned()))?;
        Ok(listing
            .lines()
            .map(str::trim)
            .filter(|name| name.starts_with(prefix))
            .map(str::to_owned)
            .collect())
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
        match self.stream(command, output, None)? {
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
        self.stream(command, output, Some(&spec.name))
            .map(|(code, _)| code)
    }

    fn kill(&self, name: &str) {
        // The container may already be gone (`--rm`): the answer does not matter.
        let _ = self.probe(&["kill", name]);
    }

    fn stop_client(&self, name: &str, signal: ClientSignal) {
        let client = locked(&self.clients).get(name).cloned();
        let Some(client) = client else { return };
        let mut client = locked(&client);
        // Only an unreaped process: once reaped, its pid may belong to another process.
        if !matches!(client.try_wait(), Ok(None)) {
            return;
        }
        match signal {
            ClientSignal::Kill => {
                let _ = client.kill();
            }
            ClientSignal::Terminate => {
                // `std` can only send SIGKILL, and `unsafe` and new dependencies are out: ask
                // `kill(1)` by absolute path, with an empty environment, for exactly this pid.
                let _ = Command::new("/bin/kill")
                    .args(["-s", "TERM", &client.id().to_string()])
                    .env_clear()
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}
