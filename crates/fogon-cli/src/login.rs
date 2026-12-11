//! `fogon login` and `fogon logout`: check the token of a remote orchestrator and keep it in the
//! system keychain, or remove it. The local orchestrator needs no login.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use fogon_core::factory::application::{
    CredentialError, CredentialKey, CredentialStore, Environment,
};
use fogon_core::factory::domain::OrchestratorMode;
use fogon_core::shared::domain::Secret;
use fogon_orchestrator_client::{UserClient, normalize_base_url};

use crate::config::{self, destination_of};
use crate::say;

/// Exit code of a usage error.
const USAGE: u8 = 2;

/// Asks the person at the terminal. Absent when the run is not interactive.
pub(crate) trait Prompter {
    /// Asks one question; the answer is one line, without its line end.
    fn line(&mut self, question: &str) -> std::io::Result<String>;
    /// Asks for a secret without echoing it.
    fn secret(&mut self, question: &str) -> std::io::Result<String>;
}

/// The terminal: questions on stderr, the secret read with echo off.
pub(crate) struct Terminal;

impl Prompter for Terminal {
    fn line(&mut self, question: &str) -> std::io::Result<String> {
        let mut err = std::io::stderr();
        write!(err, "{question}")?;
        err.flush()?;
        Ok(trim_line(&stdin_line()?))
    }

    fn secret(&mut self, question: &str) -> std::io::Result<String> {
        rpassword::prompt_password(question)
    }
}

/// One line of the process's standard input, with its line end. The lock lives only inside this
/// call, so nothing else that reads stdin can ever wait on a lock held here.
pub(crate) fn stdin_line() -> std::io::Result<String> {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line)
}

/// What `fogon login` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct LoginArgs {
    /// Base URL of the orchestrator (default: `orchestrator.url` of `factory.yaml`).
    #[arg(long, value_name = "URL")]
    pub(crate) url: Option<String>,
    /// Read the token from one line of standard input, for example
    /// `fogon login --token-stdin < token-file` or piped from a password manager. Never `echo`
    /// the token: it stays in your shell history.
    #[arg(long)]
    pub(crate) token_stdin: bool,
    /// Never ask: a missing answer is a usage error.
    #[arg(long)]
    pub(crate) no_input: bool,
}

/// Where a command gets its input and keychain from.
pub(crate) struct Session<'a> {
    pub(crate) config: &'a Path,
    pub(crate) env: &'a dyn Environment,
    pub(crate) store: &'a dyn CredentialStore,
    /// Reads one line of standard input, for `--token-stdin`. It takes the stdin lock only for
    /// the duration of the call: a lock held across calls deadlocks with [`Terminal`].
    pub(crate) stdin: &'a mut dyn FnMut() -> std::io::Result<String>,
    /// `None` when the run cannot or must not ask (`--no-input`, stdin is not a terminal).
    pub(crate) prompter: Option<&'a mut dyn Prompter>,
}

/// A line without its `\n` or `\r\n`.
fn trim_line(line: &str) -> String {
    line.trim_end_matches(['\n', '\r']).to_owned()
}

pub(crate) fn usage(err: &mut dyn Write, message: &str) -> ExitCode {
    say(err, &format!("error: {message}"));
    ExitCode::from(USAGE)
}

/// `fogon login` on the process's own standard input.
pub(crate) fn run_login(
    (out, err): (&mut impl Write, &mut impl Write),
    config: &Path,
    store: &dyn CredentialStore,
    args: LoginArgs,
) -> ExitCode {
    let ask = !args.no_input && std::io::stdin().is_terminal();
    let mut terminal = Terminal;
    let mut session = Session {
        config,
        env: &crate::ProcessEnvironment,
        store,
        stdin: &mut stdin_line,
        prompter: ask.then_some(&mut terminal as &mut dyn Prompter),
    };
    login(out, err, &mut session, args)
}

/// `fogon logout`: no input is read.
pub(crate) fn run_logout(
    (out, err): (&mut impl Write, &mut impl Write),
    config: &Path,
    store: &dyn CredentialStore,
    url: Option<String>,
) -> ExitCode {
    let session = Session {
        config,
        env: &crate::ProcessEnvironment,
        store,
        stdin: &mut || Ok(String::new()),
        prompter: None,
    };
    logout(out, err, &session, url)
}

/// What the file says about where to log in.
pub(crate) enum FileUrl {
    /// The file has no say (absent, or it does not load; the latter was said on `err`).
    None,
    /// A local orchestrator: there is nothing to log in to.
    Local,
    /// A remote orchestrator at this URL.
    Remote(String),
}

fn from_file(err: &mut dyn Write, session: &Session<'_>) -> FileUrl {
    match config::orchestrator_of(session.config, session.env) {
        config::OrchestratorFile::Absent => FileUrl::None,
        config::OrchestratorFile::Loaded(OrchestratorMode::Local, _) => FileUrl::Local,
        config::OrchestratorFile::Loaded(OrchestratorMode::Remote, url) => {
            url.map_or(FileUrl::None, FileUrl::Remote)
        }
        config::OrchestratorFile::Unloadable(problems) => {
            let path = session.config.display();
            say(
                err,
                &format!("warning: {path} cannot be loaded, so its orchestrator URL is not used:"),
            );
            for problem in problems {
                say(err, &format!("  {problem}"));
            }
            FileUrl::None
        }
    }
}

/// Where to log in: the normalized base URL, and whether it came from the file.
pub(crate) struct Target {
    pub(crate) base_url: String,
    /// Whether the URL came from the file rather than from `--url`.
    pub(crate) url_from_file: bool,
}

/// What `resolve_target` found.
pub(crate) enum Resolved {
    /// Log in here.
    Remote(Target),
    /// The file says the orchestrator is local: no login.
    Local,
}

/// The URL from the flag, else the file, else a prompt. On failure the problem is printed and the
/// exit code returned.
pub(crate) fn resolve_target(
    err: &mut dyn Write,
    session: &mut Session<'_>,
    url: Option<String>,
) -> Result<Resolved, ExitCode> {
    let file = from_file(err, session);
    let url_from_file = url.is_none() && matches!(file, FileUrl::Remote(_));
    let file_url = match file {
        FileUrl::Local if url.is_none() => return Ok(Resolved::Local),
        FileUrl::Remote(url) => Some(url),
        FileUrl::Local | FileUrl::None => None,
    };
    let url = match answer(url, file_url, &mut session.prompter, "Orchestrator URL: ") {
        Ok(Some(url)) => url,
        Ok(None) => {
            return Err(usage(
                err,
                "--url is required (or set orchestrator.url in factory.yaml)",
            ));
        }
        Err(()) => return Err(interrupted(err)),
    };
    match normalize_base_url(&url) {
        Ok(base_url) => Ok(Resolved::Remote(Target {
            base_url,
            url_from_file,
        })),
        Err(problem) => Err(usage(err, &format!("the URL is invalid: {problem}"))),
    }
}

/// `fogon login`; returns the exit code.
pub(crate) fn login(
    out: &mut dyn Write,
    err: &mut dyn Write,
    session: &mut Session<'_>,
    args: LoginArgs,
) -> ExitCode {
    let target = match resolve_target(err, session, args.url) {
        Ok(Resolved::Remote(target)) => target,
        Ok(Resolved::Local) => {
            say(
                out,
                "the orchestrator is local: no login is needed (set `orchestrator.mode: remote` and `url` to use a remote one)",
            );
            return ExitCode::SUCCESS;
        }
        Err(code) => return code,
    };
    let Target {
        base_url,
        url_from_file,
    } = target;
    let host = destination_of(&base_url);
    // Where the token is about to go, and where that came from, before it is typed or read.
    let origin = url_from_file.then_some(session.config);
    announce(out, &host, origin);
    let token = match read_token(session, args.token_stdin, &host) {
        Ok(token) => token,
        Err(code) => {
            return match code {
                TokenProblem::Usage(message) => usage(err, message),
                TokenProblem::Interrupted => interrupted(err),
            };
        }
    };
    let client = match UserClient::new(&base_url, token.expose()) {
        Ok(client) => client,
        Err(error) => {
            say(err, &format!("error: the token is not usable: {error}"));
            return ExitCode::FAILURE;
        }
    };
    if !check(err, &client) {
        return ExitCode::FAILURE;
    }
    say(out, &format!("ok   orchestrator {host} accepted the token"));
    store(
        out,
        err,
        session.store,
        &CredentialKey::orchestrator(&base_url),
        &token,
    )
}

/// Says where the token is going (`from` names the file the URL came from, when it did).
fn announce(out: &mut dyn Write, host: &str, from: Option<&Path>) {
    match from {
        Some(file) => say(
            out,
            &format!("orchestrator: {host} (from {})", file.display()),
        ),
        None => say(out, &format!("orchestrator: {host}")),
    }
}

/// The value of a flag, else of the file, else asked; `None` when none of them has it.
fn answer(
    flag: Option<String>,
    file: Option<String>,
    prompter: &mut Option<&mut dyn Prompter>,
    question: &str,
) -> Result<Option<String>, ()> {
    if let Some(value) = flag.or(file) {
        return Ok(Some(value));
    }
    let Some(prompter) = prompter else {
        return Ok(None);
    };
    match prompter.line(question) {
        Ok(line) if !line.trim().is_empty() => Ok(Some(line.trim().to_owned())),
        Ok(_) => Ok(None),
        Err(_) => Err(()),
    }
}

enum TokenProblem {
    Usage(&'static str),
    Interrupted,
}

fn read_token(
    session: &mut Session<'_>,
    from_stdin: bool,
    host: &str,
) -> Result<Secret, TokenProblem> {
    let line = if from_stdin {
        match (session.stdin)() {
            Ok(line) => trim_line(&line),
            Err(_) => return Err(TokenProblem::Interrupted),
        }
    } else if let Some(prompter) = session.prompter.as_mut() {
        prompter
            .secret(&format!("Token for {host}: "))
            .map_err(|_| TokenProblem::Interrupted)?
    } else {
        return Err(TokenProblem::Usage(
            "the token is read from a prompt or with --token-stdin",
        ));
    };
    if line.trim().is_empty() {
        return Err(TokenProblem::Usage("the token is empty"));
    }
    Ok(Secret::new(line))
}

pub(crate) fn interrupted(err: &mut dyn Write) -> ExitCode {
    say(err, "error: interrupted; nothing was stored");
    ExitCode::FAILURE
}

/// Asks the orchestrator for its projects, which proves it is there and accepts the token.
/// `false` after printing the problem.
pub(crate) fn check(err: &mut dyn Write, client: &UserClient) -> bool {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return false;
    };
    match runtime.block_on(client.check()) {
        Ok(()) => true,
        Err(error) => {
            say(err, &format!("error: {error}"));
            false
        }
    }
}

fn store(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    key: &CredentialKey,
    token: &Secret,
) -> ExitCode {
    let name = store.name();
    let replaced = match store.get(key) {
        Ok(previous) => previous.is_some(),
        Err(reason) => return store_failed(err, "store the token in", name, reason),
    };
    if let Err(reason) = store.set(key, token) {
        return store_failed(err, "store the token in", name, reason);
    }
    let suffix = if replaced {
        " (replaced the previous one)"
    } else {
        ""
    };
    say(out, &format!("Token stored in {name}{suffix}."));
    ExitCode::SUCCESS
}

pub(crate) fn store_failed(
    err: &mut dyn Write,
    action: &str,
    name: &str,
    reason: CredentialError,
) -> ExitCode {
    say(err, &format!("error: cannot {action} {name}: {reason}"));
    if reason == CredentialError::Unavailable {
        say(
            err,
            &format!(
                "hint: set the environment variable {} instead",
                config::TOKEN_VARIABLE
            ),
        );
    }
    ExitCode::FAILURE
}

/// `fogon logout`; returns the exit code. Never contacts the orchestrator.
pub(crate) fn logout(
    out: &mut dyn Write,
    err: &mut dyn Write,
    session: &Session<'_>,
    url: Option<String>,
) -> ExitCode {
    let from_the_file = || match config::orchestrator_of(session.config, session.env) {
        config::OrchestratorFile::Loaded(_, url) => url,
        _ => None,
    };
    let Some(url) = url.or_else(from_the_file) else {
        return usage(
            err,
            "--url is required (or set orchestrator.url in factory.yaml)",
        );
    };
    let base_url = match normalize_base_url(&url) {
        Ok(base_url) => base_url,
        Err(problem) => return usage(err, &format!("the URL is invalid: {problem}")),
    };
    let host = destination_of(&base_url);
    let name = session.store.name();
    match session
        .store
        .delete(&CredentialKey::orchestrator(&base_url))
    {
        Ok(true) => say(
            out,
            &format!("Removed the orchestrator token for {host} from {name}."),
        ),
        Ok(false) => say(out, &format!("No orchestrator token stored for {host}.")),
        Err(reason) => return store_failed(err, "remove the token from", name, reason),
    }
    ExitCode::SUCCESS
}
