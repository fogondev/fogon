//! `fogon login` and `fogon logout`: check a Multica token and keep it in the system keychain,
//! or remove it.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use fogon_core::factory::application::{
    CredentialError, CredentialKey, CredentialStore, Environment, Orchestrator,
};
use fogon_core::factory::domain::TokenSource;
use fogon_core::shared::domain::Secret;
use fogon_multica::{MulticaOrchestrator, destination_of, normalize_base_url};

use crate::{config, say};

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
    /// Base URL of Multica (default: `orchestrator.url` of `factory.yaml`).
    #[arg(long, value_name = "URL")]
    pub(crate) url: Option<String>,
    /// Workspace slug (default: `orchestrator.workspace` of `factory.yaml`).
    #[arg(long, value_name = "SLUG")]
    pub(crate) workspace: Option<String>,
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

/// The URL and workspace of the file, when it has them. A file that exists and does not load is
/// said on `err`, with what to change, before anything is asked.
fn from_file(err: &mut dyn Write, session: &Session<'_>) -> Option<(String, String, TokenSource)> {
    match config::orchestrator_of(session.config, session.env) {
        config::OrchestratorFile::Absent => None,
        config::OrchestratorFile::Loaded(url, workspace, token) => Some((url, workspace, token)),
        config::OrchestratorFile::Unloadable(problems) => {
            let path = session.config.display();
            say(
                err,
                &format!(
                    "warning: {path} cannot be loaded, so its URL and workspace are not used:"
                ),
            );
            for problem in problems {
                say(err, &format!("  {problem}"));
            }
            say(
                err,
                &format!(
                    "hint: the token that `fogon login` stores is used only when {path} has no `token:` line. To use it, remove the\n  `token:` line and write `url:` and `workspace:` as plain values; or set the variables the file names."
                ),
            );
            None
        }
    }
}

/// `fogon login` on the process's own standard input. `ask` says whether it may prompt.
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

/// Where to log in: the normalized base URL and the workspace, and what the file says about the
/// token.
pub(crate) struct Target {
    pub(crate) base_url: String,
    pub(crate) workspace: String,
    /// Whether the URL came from the file rather than from `--url`.
    pub(crate) url_from_file: bool,
    pub(crate) file_token: Option<TokenSource>,
}

/// The URL and workspace from the flags, else the file, else a prompt. On failure the problem is
/// printed and the exit code returned.
pub(crate) fn resolve_target(
    err: &mut dyn Write,
    session: &mut Session<'_>,
    url: Option<String>,
    workspace: Option<String>,
) -> Result<Target, ExitCode> {
    let file = from_file(err, session);
    // The file's URL is used only when `--url` is not given: say so, with the file, later.
    let url_from_file = url.is_none() && file.is_some();
    let url = match answer(
        url,
        file.as_ref().map(|f| f.0.clone()),
        &mut session.prompter,
        "Multica URL: ",
    ) {
        Ok(Some(url)) => url,
        Ok(None) => {
            return Err(usage(
                err,
                "--url is required (or set orchestrator.url in factory.yaml)",
            ));
        }
        Err(()) => return Err(interrupted(err)),
    };
    let workspace = match answer(
        workspace,
        file.as_ref().map(|f| f.1.clone()),
        &mut session.prompter,
        "Multica workspace (slug): ",
    ) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => {
            return Err(usage(
                err,
                "--workspace is required (or set orchestrator.workspace in factory.yaml)",
            ));
        }
        Err(()) => return Err(interrupted(err)),
    };
    match normalize_base_url(&url) {
        Ok(base_url) => Ok(Target {
            base_url,
            workspace,
            url_from_file,
            file_token: file.map(|f| f.2),
        }),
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
    let target = match resolve_target(err, session, args.url, args.workspace) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let Target {
        base_url,
        workspace,
        url_from_file,
        file_token,
    } = target;
    let host = destination_of(&base_url);
    // Where the token is about to go, and where that came from, before it is typed or read.
    let origin = url_from_file.then_some(session.config);
    announce(out, &host, origin, file_token.as_ref());
    let token = match read_token(session, args.token_stdin, &host) {
        Ok(token) => token,
        Err(code) => {
            return match code {
                TokenProblem::Usage(message) => usage(err, message),
                TokenProblem::Interrupted => interrupted(err),
            };
        }
    };
    let adapter = match MulticaOrchestrator::new(&base_url, token.expose(), &workspace) {
        Ok(adapter) => adapter,
        Err(error) => {
            say(err, &format!("error: {}", config::describe(&error)));
            return ExitCode::FAILURE;
        }
    };
    let Some(version) = check(err, &adapter) else {
        return ExitCode::FAILURE;
    };
    say(
        out,
        &format!("ok   Multica {version}, workspace {workspace}"),
    );
    store(
        out,
        err,
        session.store,
        &CredentialKey::orchestrator(&base_url),
        &token,
    )
}

/// Says where the token is going (`from` names the file the URL came from, when it did), and
/// notes a token variable the file names.
fn announce(out: &mut dyn Write, host: &str, from: Option<&Path>, token: Option<&TokenSource>) {
    match from {
        Some(file) => say(
            out,
            &format!("orchestrator: {host} (from {})", file.display()),
        ),
        None => say(out, &format!("orchestrator: {host}")),
    }
    if let Some(TokenSource::Environment { variable, .. }) = token {
        say(
            out,
            &format!(
                "note: factory.yaml takes the token from ${{{variable}}}; the stored token is used only without that line"
            ),
        );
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
            .secret(&format!("Multica token for {host}: "))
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

/// Asks Multica for its version, which proves the token and the workspace. `None` after printing
/// the problem.
pub(crate) fn check(err: &mut dyn Write, adapter: &MulticaOrchestrator) -> Option<String> {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return None;
    };
    match runtime.block_on(adapter.version()) {
        Ok(version) => Some(version),
        Err(error) => {
            say(err, &format!("error: {error}"));
            None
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
            "hint: use orchestrator.token: ${MULTICA_API_TOKEN} in factory.yaml instead",
        );
    }
    ExitCode::FAILURE
}

/// `fogon logout`; returns the exit code. Never contacts Multica.
pub(crate) fn logout(
    out: &mut dyn Write,
    err: &mut dyn Write,
    session: &Session<'_>,
    url: Option<String>,
) -> ExitCode {
    let from_the_file = || match config::orchestrator_of(session.config, session.env) {
        config::OrchestratorFile::Loaded(url, ..) => Some(url),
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
            &format!("Removed the Multica token for {host} from {name}."),
        ),
        Ok(false) => say(out, &format!("No Multica token stored for {host}.")),
        Err(reason) => return store_failed(err, "remove the token from", name, reason),
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use std::cell::RefCell;
    use std::collections::HashMap;

    use fogon_multica_emulator::{Emulator, Seed};

    use super::*;

    const TOKEN: &str = "mul_dummy_interactive_T0KEN";

    /// A keychain in memory.
    #[derive(Default)]
    struct MemoryStore(RefCell<HashMap<String, String>>);

    impl CredentialStore for MemoryStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
            Ok(self.0.borrow().get(key.account()).map(Secret::new))
        }

        fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError> {
            self.0
                .borrow_mut()
                .insert(key.account().to_owned(), secret.expose().to_owned());
            Ok(())
        }

        fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError> {
            Ok(self.0.borrow_mut().remove(key.account()).is_some())
        }

        fn name(&self) -> &'static str {
            "the memory keychain"
        }
    }

    /// Answers in order and remembers what it was asked.
    struct Scripted {
        answers: Vec<String>,
        asked: Vec<String>,
    }

    impl Prompter for Scripted {
        fn line(&mut self, question: &str) -> std::io::Result<String> {
            self.asked.push(question.to_owned());
            Ok(self.answers.remove(0))
        }

        fn secret(&mut self, question: &str) -> std::io::Result<String> {
            self.asked.push(question.to_owned());
            Ok(self.answers.remove(0))
        }
    }

    struct NoEnvironment;

    impl Environment for NoEnvironment {
        fn var(&self, _name: &str) -> Option<String> {
            None
        }
    }

    fn emulator() -> Emulator {
        let seed = format!(
            r#"{{"token": "{TOKEN}", "workspace": {{"id": "00000000-0000-4000-8000-000000000001", "slug": "acme"}},
                "statuses": [{{"key": "todo"}}, {{"key": "done"}}, {{"key": "cancelled"}}]}}"#
        );
        Emulator::start(Seed::from_json(&seed).unwrap()).unwrap()
    }

    #[test]
    fn it_asks_for_what_is_missing_in_order_and_hides_the_token() {
        let multica = emulator();
        let store = MemoryStore::default();
        let mut prompter = Scripted {
            answers: vec![
                multica.url().to_owned(),
                "acme".to_owned(),
                TOKEN.to_owned(),
            ],
            asked: Vec::new(),
        };
        let mut session = Session {
            config: Path::new("no-such-factory.yaml"),
            env: &NoEnvironment,
            store: &store,
            stdin: &mut || Ok(String::new()),
            prompter: Some(&mut prompter),
        };
        let args = LoginArgs {
            url: None,
            workspace: None,
            token_stdin: false,
            no_input: false,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = login(&mut out, &mut err, &mut session, args);
        assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
        let host = multica.url().strip_prefix("http://").unwrap();
        assert_eq!(
            prompter.asked,
            [
                "Multica URL: ".to_owned(),
                "Multica workspace (slug): ".to_owned(),
                format!("Multica token for {host}: "),
            ]
        );
        let shown = String::from_utf8_lossy(&out);
        assert!(
            shown.contains("Token stored in the memory keychain."),
            "{shown}"
        );
        assert!(!shown.contains(TOKEN));
        assert_eq!(store.0.borrow().values().collect::<Vec<_>>(), [TOKEN]);
    }

    #[test]
    fn an_empty_answer_to_the_url_is_a_usage_error() {
        let store = MemoryStore::default();
        let mut prompter = Scripted {
            answers: vec![String::new()],
            asked: Vec::new(),
        };
        let mut session = Session {
            config: Path::new("no-such-factory.yaml"),
            env: &NoEnvironment,
            store: &store,
            stdin: &mut || Ok(String::new()),
            prompter: Some(&mut prompter),
        };
        let args = LoginArgs {
            url: None,
            workspace: None,
            token_stdin: false,
            no_input: false,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            login(&mut out, &mut err, &mut session, args),
            ExitCode::from(2)
        );
        assert!(String::from_utf8_lossy(&err).contains("--url"));
    }
}
