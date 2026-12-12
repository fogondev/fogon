//! `fogon secret`: the end-to-end encrypted secrets of agents and projects (S6, D143). The value is
//! read from standard input, encrypted here to the public keys of the runtimes and sent as
//! ciphertext: the orchestrator, its database and its logs never see it. It is never an argument.

use std::io::{Read, Write};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use fogon_core::factory::application::CredentialStore;
use fogon_core::work::application::WorkError;
use fogon_core::work::domain::{AgentName, SecretName, SecretScope};
use fogon_orchestrator_client::{MAX_SECRET_VALUE_BYTES, UserClient, check_value};

use crate::agent::Conn;
use crate::orchestrator::{client, current_thread, failed, usage};
use crate::say;

#[derive(Debug, Subcommand)]
pub(crate) enum SecretCommand {
    /// Set a secret of an agent or a project, encrypted to the runtimes you pick.
    ///
    /// The value is read from standard input (one trailing newline is dropped; a value with line
    /// breaks is refused) and encrypted on this machine to the public key of each runtime: by
    /// default every runtime of the workspace that has a key, or the ones named with `--runtime`.
    /// The orchestrator stores ciphertext only. Each run gets the secrets of its agent and its
    /// project as environment variables of the agent process (a project secret wins over an
    /// agent secret of the same name), never in the prompt, and they are redacted from its
    /// events. Setting a secret again replaces it. With `--token-stdin` the first line of
    /// standard input is the token and the rest is the value. Needs an admin token.
    Set(SetArgs),
    /// List the secrets of the workspace: scope, name and the runtimes that can open each. Never
    /// a value (needs an admin token).
    Ls(Conn),
    /// Delete a secret (needs an admin token).
    Rm(RmArgs),
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("scope").required(true).args(["agent", "project"])))]
pub(crate) struct Target {
    /// The secret belongs to this agent: every run of the agent gets it.
    #[arg(long, value_name = "AGENT")]
    agent: Option<String>,
    /// The secret belongs to this project: every run of the project gets it.
    #[arg(long, value_name = "PROJECT")]
    project: Option<String>,
}

impl Target {
    fn scope(&self) -> Result<SecretScope, String> {
        match (&self.agent, &self.project) {
            (Some(agent), None) => AgentName::new(agent)
                .map(SecretScope::Agent)
                .map_err(|error| format!("--agent {agent}: {error}")),
            (None, Some(project)) => Ok(SecretScope::Project(project.clone())),
            _ => Err("name one of --agent or --project".to_owned()),
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct SetArgs {
    /// The variable the run sees: letters, digits and `_`, not starting with a digit.
    name: String,
    #[command(flatten)]
    target: Target,
    /// Encrypt only to this runtime (by name). Repeatable. Without it: every runtime with a key.
    #[arg(long = "runtime", value_name = "RUNTIME")]
    runtimes: Vec<String>,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct RmArgs {
    /// The secret's name.
    name: String,
    #[command(flatten)]
    target: Target,
    #[command(flatten)]
    conn: Conn,
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: SecretCommand,
    store: &dyn CredentialStore,
) -> ExitCode {
    run_with(out, err, command, store, &mut Stdin)
}

/// Standard input, locked only for the duration of each read: the token line is read through
/// `crate::login::stdin_line`, which takes the same lock, so a lock held across both deadlocks.
struct Stdin;

impl Read for Stdin {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::io::stdin().lock().read(buf)
    }
}

/// [`run`] with the input given, so a test can feed it.
pub(crate) fn run_with(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: SecretCommand,
    store: &dyn CredentialStore,
    stdin: &mut dyn Read,
) -> ExitCode {
    let name = |text: &str| SecretName::new(text).map_err(|error| error.to_string());
    let (conn, action) = match command {
        SecretCommand::Set(args) => {
            let parsed = name(&args.name)
                .and_then(|n| args.target.scope().map(|scope| (n, scope)))
                .map(|(n, scope)| Action::Set(scope, n, args.runtimes));
            match parsed {
                Ok(action) => (args.conn, action),
                Err(message) => return usage(err, &message),
            }
        }
        SecretCommand::Ls(conn) => (conn, Action::Ls),
        SecretCommand::Rm(args) => {
            match name(&args.name).and_then(|n| args.target.scope().map(|s| (n, s))) {
                Ok((n, scope)) => (args.conn, Action::Rm(scope, n)),
                Err(message) => return usage(err, &message),
            }
        }
    };
    // The token is read first (one line) and then the value: both come from standard input.
    let client = match client(
        err,
        store,
        &conn.orchestrator,
        conn.token_stdin,
        conn.workspace.as_deref(),
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let value = match &action {
        Action::Set(..) => match read_value(stdin) {
            Ok(value) => Some(value),
            Err(message) => return usage(err, &message),
        },
        _ => None,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    runtime.block_on(execute(out, err, &client, action, value.as_deref()))
}

enum Action {
    Set(SecretScope, SecretName, Vec<String>),
    Ls,
    Rm(SecretScope, SecretName),
}

/// The value: all of standard input, minus one trailing line end. Never empty, never more than
/// one line (an environment file cannot carry a line break), never NUL.
fn read_value(stdin: &mut dyn Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    stdin
        .take(u64::try_from(MAX_SECRET_VALUE_BYTES).unwrap_or(u64::MAX) + 2)
        .read_to_end(&mut bytes)
        .map_err(|_| "could not read the value from standard input".to_owned())?;
    let mut text = String::from_utf8(bytes)
        .map_err(|_| "the value on standard input is not UTF-8 text".to_owned())?;
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    if text.is_empty() {
        return Err("standard input has no value: pipe it in, for example `pass show x | fogon secret set NAME ...`".to_owned());
    }
    check_value(&text)?;
    Ok(text)
}

fn refused(err: &mut dyn Write, error: &WorkError) -> ExitCode {
    failed(err, &format!("the orchestrator refused: {error}"))
}

async fn execute(
    out: &mut dyn Write,
    err: &mut dyn Write,
    client: &UserClient,
    action: Action,
    value: Option<&str>,
) -> ExitCode {
    match action {
        Action::Set(scope, name, runtimes) => {
            let chosen = (!runtimes.is_empty()).then_some(runtimes.as_slice());
            match client
                .set_secret(&scope, &name, value.unwrap_or_default(), chosen)
                .await
            {
                Ok(stored) => {
                    say(
                        err,
                        &format!(
                            "set {scope} {name}, encrypted to: {}",
                            stored.runtimes.join(", ")
                        ),
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => refused(err, &error),
            }
        }
        Action::Ls => match client.secrets().await {
            Ok(secrets) => {
                for secret in secrets {
                    say(
                        out,
                        &format!(
                            "{:<28} {:<24} {}",
                            secret.scope,
                            secret.name,
                            if secret.runtimes.is_empty() {
                                "-".to_owned()
                            } else {
                                secret.runtimes.join(",")
                            }
                        ),
                    );
                }
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
        Action::Rm(scope, name) => match client.delete_secret(&scope, &name).await {
            Ok(()) => {
                say(err, &format!("removed {scope} {name}"));
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_is_one_line_without_its_line_end() {
        assert_eq!(read_value(&mut "abc\n".as_bytes()).unwrap(), "abc");
        assert_eq!(read_value(&mut "abc\r\n".as_bytes()).unwrap(), "abc");
        assert_eq!(read_value(&mut "a b ".as_bytes()).unwrap(), "a b ");
    }

    #[test]
    fn an_empty_multiline_or_oversized_value_is_refused_without_echoing_it() {
        assert!(read_value(&mut "".as_bytes()).is_err());
        assert!(read_value(&mut "\n".as_bytes()).is_err());
        let multi = read_value(&mut "top\nsecret\n".as_bytes()).unwrap_err();
        assert!(!multi.contains("top"));
        assert!(read_value(&mut "a\0b".as_bytes()).is_err());
        let big = "x".repeat(MAX_SECRET_VALUE_BYTES + 1);
        assert!(read_value(&mut big.as_bytes()).is_err());
    }

    /// The checks moved to the client crate so `fogond` applies the same ones: the CLI's words stay.
    #[test]
    fn the_refusals_of_the_cli_keep_their_words() {
        assert_eq!(
            read_value(&mut "top\nsecret\n".as_bytes()).unwrap_err(),
            "the value has a line break or a NUL: a secret is a single line"
        );
        assert_eq!(
            read_value(&mut "a\0b".as_bytes()).unwrap_err(),
            "the value has a line break or a NUL: a secret is a single line"
        );
        let big = "x".repeat(MAX_SECRET_VALUE_BYTES + 1);
        assert_eq!(
            read_value(&mut big.as_bytes()).unwrap_err(),
            format!("a secret is at most {MAX_SECRET_VALUE_BYTES} bytes")
        );
        assert!(
            read_value(&mut "\n".as_bytes())
                .unwrap_err()
                .starts_with("standard input has no value: pipe it in")
        );
    }
}
