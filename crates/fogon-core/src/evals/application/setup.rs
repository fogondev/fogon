//! `fogon eval setup` and the eval lines of `fogon doctor` (E13, E14), through the
//! `ContainerEngine`, `CredentialStore` and `Terminal` ports.

use std::io::Write;

use crate::evals::domain::{
    ContainerSpec, EVAL_IMAGE, HostContext, TokenProblem, is_local_endpoint, parse_token,
    printable, refuse_agent_context,
};
use crate::factory::application::{CredentialError, CredentialKey, CredentialStore};

/// What the engine said about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    /// There is no `docker` CLI.
    NotFound,
    /// The CLI cannot reach an engine.
    NotRunning,
    /// An engine answered.
    Running {
        /// The server's version.
        server_version: String,
        /// The current context's name.
        context: String,
        /// The endpoint the client talks to (`DOCKER_HOST`, else the context's).
        endpoint: String,
    },
}

/// What the engine says about an image (R3 of FOGO-84).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    /// The content id, `sha256:` and 64 hex digits.
    pub id: String,
    /// The Claude Code version the image's label names; `None` when it is empty or not numeric.
    pub claude_code_version: Option<String>,
}

/// A failed engine call; its text is untrusted engine output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct EngineError(pub String);

/// Port to a Docker-compatible engine, through the `docker` CLI.
pub trait ContainerEngine {
    /// Whether an engine is there and which.
    fn status(&self) -> EngineStatus;

    /// Whether the image reference exists locally.
    ///
    /// # Errors
    ///
    /// [`EngineError`] when the engine cannot answer.
    fn image_present(&self, reference: &str) -> Result<bool, EngineError>;

    /// The content id and the Claude Code version label of a local image.
    ///
    /// # Errors
    ///
    /// [`EngineError`] when the image is missing, the answer is not a `sha256:` content id, or
    /// the engine cannot answer.
    fn image_info(&self, reference: &str) -> Result<ImageInfo, EngineError>;

    /// The names of the running containers whose name starts with `prefix`.
    ///
    /// # Errors
    ///
    /// [`EngineError`] when the engine cannot answer.
    fn running(&self, prefix: &str) -> Result<Vec<String>, EngineError>;

    /// The local references (`repository:tag`) of a repository.
    ///
    /// # Errors
    ///
    /// [`EngineError`] when the engine cannot answer.
    fn images(&self, repository: &str) -> Result<Vec<String>, EngineError>;

    /// Builds `reference` from `dockerfile` with `context` as the build context, passing each
    /// output line to `output`.
    ///
    /// # Errors
    ///
    /// [`EngineError`] with the tail of the output when the build fails.
    fn build(
        &self,
        reference: &str,
        dockerfile: &str,
        context: &str,
        output: &mut dyn FnMut(&str),
    ) -> Result<(), EngineError>;

    /// Runs a container to its end, passing each output line to `output`; its exit code. The token
    /// is given only when the spec asks for it, and only to the client's environment.
    ///
    /// # Errors
    ///
    /// [`EngineError`] when the engine cannot start it.
    fn run(
        &self,
        spec: &ContainerSpec,
        token: Option<&crate::shared::domain::Secret>,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, EngineError>;

    /// Kills a running container by name (`docker kill <name>`). It takes `&self`, so a turn's
    /// line callback and its watchdog thread can call it while [`ContainerEngine::run`] is
    /// blocked. A container that is already gone is not an error.
    fn kill(&self, name: &str);

    /// Signals the `docker` client process that [`ContainerEngine::run`] started for the
    /// container `name`, the escalation after `docker kill` was ignored (CISO S1): SIGTERM, which
    /// the client forwards to the container, then SIGKILL. It takes `&self` and may be called while
    /// `run` is blocked; it does nothing when no client is running for `name`.
    fn stop_client(&self, name: &str, signal: ClientSignal);
}

/// How hard to stop a `docker` client process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientSignal {
    /// SIGTERM: the client forwards it to the container (`--sig-proxy`).
    Terminate,
    /// SIGKILL: the client dies at once.
    Kill,
}

/// The person at the terminal, only through `/dev/tty`.
pub trait Terminal {
    /// Whether a controlling terminal can be opened.
    fn available(&self) -> bool;
    /// Asks for a secret without echo.
    ///
    /// # Errors
    ///
    /// The terminal's error when it cannot be read.
    fn hidden(&mut self, question: &str) -> std::io::Result<String>;
    /// Asks a yes/no question; only `y` or `yes` is yes.
    ///
    /// # Errors
    ///
    /// The terminal's error when it cannot be read.
    fn confirm(&mut self, question: &str) -> std::io::Result<bool>;
}

/// The eval token's entry in the keychain (E13).
#[must_use]
pub fn eval_credential_key() -> CredentialKey {
    CredentialKey::eval_provider()
}

/// What `fogon eval setup` was asked.
#[derive(Debug, Clone)]
pub struct SetupRequest<'a> {
    /// Delete the stored token and do nothing else.
    pub forget: bool,
    /// Rebuild the image even when it is present, and offer to replace the token.
    pub rebuild: bool,
    /// The image tag of the current tree.
    pub tag: &'a str,
    /// Dockerfile path, relative to the context.
    pub dockerfile: &'a str,
    /// The build context: the repository root.
    pub context: &'a str,
    /// The smoke check: the image's `container-turn --preflight-only` under the run flags.
    pub smoke: &'a ContainerSpec,
}

/// What `eval_setup` talks to.
pub struct SetupPorts<'a> {
    /// Who started the command.
    pub host: &'a dyn HostContext,
    /// The engine.
    pub engine: &'a dyn ContainerEngine,
    /// The keychain.
    pub store: &'a dyn CredentialStore,
    /// The terminal.
    pub terminal: &'a mut dyn Terminal,
}

/// Why setup stopped; the text is one line for the user, never a secret. Exit code 2.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SetupError(pub String);

fn fail<T>(message: impl Into<String>) -> Result<T, SetupError> {
    Err(SetupError(message.into()))
}

fn keychain_error(action: &str, store: &str, reason: CredentialError) -> SetupError {
    SetupError(format!("cannot {action} {store}: {reason}"))
}

/// Hint for a missing or stopped engine (E14).
const NOT_FOUND: &str =
    "eval engine: not found (install Docker; on macOS: brew install colima docker && colima start)";
const NOT_RUNNING: &str = "eval engine: not running (start it: colima start, or Docker Desktop)";

/// `fogon eval setup`: token, image and smoke check. Progress goes to `out`.
///
/// # Errors
///
/// [`SetupError`] on any refusal or failure.
pub fn eval_setup(
    ports: &mut SetupPorts<'_>,
    request: &SetupRequest<'_>,
    out: &mut dyn Write,
) -> Result<(), SetupError> {
    if let Some(reason) = refuse_agent_context(ports.host) {
        return fail(&reason);
    }
    let key = eval_credential_key();
    let store_name = ports.store.name();
    if request.forget {
        let removed = ports
            .store
            .delete(&key)
            .map_err(|e| keychain_error("remove the token from", store_name, e))?;
        let _ = writeln!(
            out,
            "{}",
            if removed {
                format!("Removed the eval token from {store_name}.")
            } else {
                "No eval token stored.".to_owned()
            }
        );
        return Ok(());
    }
    match ports.engine.status() {
        EngineStatus::NotFound => return fail(NOT_FOUND),
        EngineStatus::NotRunning => return fail(NOT_RUNNING),
        EngineStatus::Running {
            endpoint,
            server_version,
            context,
        } => {
            if !is_local_endpoint(&endpoint) {
                return fail(format!(
                    "the engine endpoint {} is not on this machine: the token would leave it",
                    printable(&endpoint)
                ));
            }
            let _ = writeln!(
                out,
                "engine: Docker {} (context {}, {})",
                printable(&server_version),
                printable(&context),
                printable(&endpoint)
            );
        }
    }
    store_token(ports, request, &key, out)?;
    build_image(ports, request, out)?;
    smoke_check(ports, request)?;
    let _ = writeln!(
        out,
        "eval setup: ok (image {EVAL_IMAGE}:{}, token in {store_name})",
        request.tag
    );
    Ok(())
}

fn store_token(
    ports: &mut SetupPorts<'_>,
    request: &SetupRequest<'_>,
    key: &CredentialKey,
    out: &mut dyn Write,
) -> Result<(), SetupError> {
    let store_name = ports.store.name();
    let present = ports
        .store
        .get(key)
        .map_err(|e| keychain_error("read the token from", store_name, e))?
        .is_some();
    if present && !request.rebuild {
        return Ok(());
    }
    if !ports.terminal.available() {
        return fail("eval setup needs an interactive terminal (/dev/tty)");
    }
    if present {
        let replace = ports
            .terminal
            .confirm("Replace the stored eval token? [y/N] ")
            .map_err(|_| SetupError("interrupted; nothing was changed".to_owned()))?;
        if !replace {
            return Ok(());
        }
    }
    let typed = ports
        .terminal
        .hidden(
            "Claude Code token for evals (from `claude setup-token`, ideally a dedicated one): ",
        )
        .map_err(|_| SetupError("interrupted; nothing was stored".to_owned()))?;
    let token =
        parse_token(&typed).map_err(|problem: TokenProblem| SetupError(problem.to_string()))?;
    ports
        .store
        .set(key, &token)
        .map_err(|e| keychain_error("store the token in", store_name, e))?;
    let _ = writeln!(out, "Token stored in {store_name}.");
    Ok(())
}

fn build_image(
    ports: &SetupPorts<'_>,
    request: &SetupRequest<'_>,
    out: &mut dyn Write,
) -> Result<(), SetupError> {
    let reference = format!("{EVAL_IMAGE}:{}", request.tag);
    let engine_error = |e: EngineError| SetupError(printable(&e.0));
    let present = ports
        .engine
        .image_present(&reference)
        .map_err(engine_error)?;
    if !present || request.rebuild {
        let _ = writeln!(out, "building {reference} (the first build takes minutes)");
        let mut show = |line: &str| {
            let _ = writeln!(out, "  {}", printable(line));
        };
        ports
            .engine
            .build(&reference, request.dockerfile, request.context, &mut show)
            .map_err(|e| SetupError(format!("the image build failed:\n{}", printable(&e.0))))?;
    }
    let stale: Vec<String> = ports
        .engine
        .images(EVAL_IMAGE)
        .map_err(engine_error)?
        .into_iter()
        .filter(|image| *image != reference)
        .collect();
    for image in stale {
        let image = printable(&image);
        let _ = writeln!(
            out,
            "old image {image}: remove it with `docker rmi {image}`"
        );
    }
    Ok(())
}

fn smoke_check(ports: &SetupPorts<'_>, request: &SetupRequest<'_>) -> Result<(), SetupError> {
    let mut lines = Vec::new();
    let code = ports
        .engine
        .run(request.smoke, None, &mut |line| lines.push(printable(line)))
        .map_err(|e| SetupError(printable(&e.0)))?;
    if code == 0 && lines.iter().any(|line| line.trim() == "preflight: ok") {
        return Ok(());
    }
    fail(format!(
        "the image's smoke check failed (exit {code}): {}",
        lines.last().map_or("no output", String::as_str)
    ))
}

/// The three eval lines of `fogon doctor` (E14). Warnings only: they never fail the doctor.
/// `tag` is the current tree's image tag, when the working directory is a Fogón source tree.
#[must_use]
pub fn eval_doctor_lines(
    engine: &dyn ContainerEngine,
    store: &dyn CredentialStore,
    tag: Option<&str>,
) -> Vec<String> {
    let mut lines = Vec::new();
    let status = engine.status();
    lines.push(match &status {
        EngineStatus::NotFound => NOT_FOUND.to_owned(),
        EngineStatus::NotRunning => NOT_RUNNING.to_owned(),
        EngineStatus::Running {
            server_version,
            context,
            ..
        } => format!(
            "eval engine: Docker {} (context {})",
            printable(server_version),
            printable(context)
        ),
    });
    lines.push(match (tag, &status) {
        (None, _) => "eval image: not checked (not in a Fogón source tree)".to_owned(),
        (Some(tag), EngineStatus::Running { .. }) => {
            let reference = format!("{EVAL_IMAGE}:{tag}");
            if engine.image_present(&reference) == Ok(true) {
                format!("eval image: {reference} present")
            } else {
                "eval image: missing or out of date (run: fogon eval setup)".to_owned()
            }
        }
        (Some(_), _) => "eval image: missing or out of date (run: fogon eval setup)".to_owned(),
    });
    lines.push(match store.get(&eval_credential_key()) {
        Ok(Some(_)) => format!("eval token: stored in {}", store.name()),
        _ => "eval token: not set (run: fogon eval setup)".to_owned(),
    });
    lines
}
