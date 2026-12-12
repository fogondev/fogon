//! `fogon orchestrator`: runs the orchestrator as a server (D118, S5b) and manages its tokens
//! (D129). The commands are thin: the wiring is `fogon-app`'s.

mod connect;

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand, ValueEnum};
use fogon_app::{ServerTuning, build_orchestrator_server_tuned};
use fogon_core::factory::application::CredentialStore;
use fogon_core::work::application::TokenKind;
use fogon_core::work::domain::WorkspaceName;
use fogon_orchestrator_client::UserClient;
use tokio::net::TcpListener;

pub(crate) use connect::{
    admin_token, keep, keychain_problem, orchestrator_url, runtime_identity_key, runtime_key,
    shutdown_signal, test_time_scale, token_from_stdin,
};

use crate::say;

/// Exit code of a usage error.
const USAGE: u8 = 2;

/// Where the server listens when `--bind` is not given: loopback, so nothing is exposed by accident.
const DEFAULT_BIND: &str = "127.0.0.1:7410";

/// `fogon orchestrator`.
#[derive(Debug, Args)]
pub(crate) struct OrchestratorArgs {
    #[command(subcommand)]
    command: OrchestratorCommand,
}

#[derive(Debug, Subcommand)]
enum OrchestratorCommand {
    /// Run the orchestrator: the control plane and its HTTP API, in this process, until SIGTERM or
    /// SIGINT.
    ///
    /// The state is the database of `--state` (default `$FOGON_STATE_PATH`, then
    /// `~/.fogon/state.db`), created and migrated when missing. It listens on `--bind` (default
    /// 127.0.0.1:7410). The server speaks plain HTTP: to reach it from another machine put a TLS
    /// proxy in front (runtimes and clients refuse plain http to anything but loopback). It prints
    /// `listening on <url>` on stderr.
    ///
    /// `--init-token` creates an operator token and prints it, alone, on stdout: it is shown once and
    /// only its hash is kept. Use it on the first start (or to get back in); every run adds one.
    /// Exit code 0 after a clean stop, 1 when it could not start, 2 on a usage error.
    Serve(ServeArgs),
    /// Create and revoke tokens (needs an admin token).
    #[command(subcommand)]
    Token(TokenCommand),
}

#[derive(Debug, Args)]
struct ServeArgs {
    /// Address to listen on (default 127.0.0.1:7410; port 0 lets the system pick one).
    #[arg(long, value_name = "ADDR", default_value = DEFAULT_BIND)]
    bind: SocketAddr,
    /// Create an operator token and print it once on stdout.
    #[arg(long)]
    init_token: bool,
    /// Read the GitHub events of the repositories the triggers list every SECS seconds (30 to 60),
    /// through the `gh` of this machine: for an orchestrator with no public URL. Off by default.
    #[arg(long, value_name = "SECS", value_parser = clap::value_parser!(u64).range(30..=60))]
    poll_github: Option<u64>,
}

#[derive(Debug, Subcommand)]
enum TokenCommand {
    /// Create a token and print it, alone, on stdout (shown once; its id goes to stderr).
    ///
    /// A `user` token is for the app, the CLI and `fogond`; a `registration` token is single use
    /// and is traded for a runtime's token by `fogon runtime register`. The admin token comes from
    /// the keychain entry of `--orchestrator`, or from one line of stdin with `--token-stdin`.
    Create(CreateArgs),
    /// Revoke a token by its id.
    Revoke(RevokeArgs),
}

/// The kind of token `create` makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Kind {
    /// For the app, the CLI and `fogond`.
    User,
    /// Single use: becomes a runtime's token.
    Registration,
}

#[derive(Debug, Args)]
struct CreateArgs {
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// The kind of token.
    #[arg(long, value_enum)]
    kind: Kind,
    /// A label to tell it apart (at most 64 bytes).
    #[arg(long, default_value = "cli")]
    label: String,
    /// How long a registration token lasts: `90s`, `30m`, `2h` or `7d` (the server's default when
    /// left out). User tokens do not expire.
    #[arg(long, value_name = "SPAN")]
    expires: Option<String>,
    /// Make a user token an admin one.
    #[arg(long)]
    admin: bool,
    /// Work in this workspace (D140): the token is made or revoked there. The operator may name any;
    /// an admin only its own. Without it, the workspace of the token that asks.
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Read the admin token from one line of standard input.
    #[arg(long)]
    token_stdin: bool,
}

#[derive(Debug, Args)]
struct RevokeArgs {
    /// The id of the token (printed when it was created).
    id: String,
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// Work in this workspace (D140): the token is made or revoked there. The operator may name any;
    /// an admin only its own. Without it, the workspace of the token that asks.
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Read the admin token from one line of standard input.
    #[arg(long)]
    token_stdin: bool,
}

/// What the commands need from the process.
pub(crate) struct Env<'a> {
    pub(crate) state: Option<PathBuf>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) store: &'a dyn CredentialStore,
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: OrchestratorArgs,
    env: Env<'_>,
) -> ExitCode {
    match args.command {
        OrchestratorCommand::Serve(args) => serve(out, err, &args, env),
        OrchestratorCommand::Token(TokenCommand::Create(args)) => {
            create(out, err, &args, env.store)
        }
        OrchestratorCommand::Token(TokenCommand::Revoke(args)) => revoke(err, &args, env.store),
    }
}

pub(crate) fn failed(err: &mut dyn Write, message: &str) -> ExitCode {
    say(err, &format!("error: {message}"));
    ExitCode::FAILURE
}

pub(crate) fn usage(err: &mut dyn Write, message: &str) -> ExitCode {
    say(err, &format!("error: {message}"));
    ExitCode::from(USAGE)
}

/// A span like `90s`, `30m`, `2h` or `7d`, in seconds.
fn seconds(span: &str) -> Result<u32, String> {
    let bad = || format!("`{span}` is not a span like 90s, 30m, 2h or 7d");
    let (digits, unit) = span.split_at(span.len().saturating_sub(1));
    let count: u32 = digits.parse().map_err(|_| bad())?;
    let factor = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return Err(bad()),
    };
    count
        .checked_mul(factor)
        .filter(|seconds| *seconds > 0)
        .ok_or_else(bad)
}

fn serve(out: &mut dyn Write, err: &mut dyn Write, args: &ServeArgs, env: Env<'_>) -> ExitCode {
    let path = match fogon_sqlite::resolve_state_path(
        env.state,
        std::env::var_os("FOGON_STATE_PATH"),
        env.home,
    ) {
        Ok(path) => path,
        Err(error) => return failed(err, &format!("{error}: pass --state")),
    };
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        return failed(
            err,
            &format!("cannot create {}: {}", parent.display(), error.kind()),
        );
    }
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return failed(err, "cannot start the async runtime");
    };
    let tuning = ServerTuning {
        clock_scale: test_time_scale(),
        poll_github: args.poll_github.map(std::time::Duration::from_secs),
    };
    runtime.block_on(async {
        let server = match build_orchestrator_server_tuned(&path, None, tuning).await {
            Ok(server) => server,
            Err(error) => {
                return failed(err, &format!("cannot open {}: {error}", path.display()));
            }
        };
        if args.init_token {
            // The bootstrap token is the operator's (D140): it belongs to no workspace and acts
            // as the administrator of all of them.
            match server.auth.issue(TokenKind::Operator, "init", None).await {
                Ok(issued) => {
                    let _ = writeln!(out, "{}", issued.secret);
                    let _ = out.flush();
                }
                Err(error) => {
                    return failed(err, &format!("cannot create the operator token: {error}"));
                }
            }
        }
        let listener = match TcpListener::bind(args.bind).await {
            Ok(listener) => listener,
            Err(error) => {
                return failed(
                    err,
                    &format!("cannot listen on {}: {}", args.bind, error.kind()),
                );
            }
        };
        let Ok(local) = listener.local_addr() else {
            return failed(err, "cannot read the listening address");
        };
        if !local.ip().is_loopback() {
            say(
                err,
                "warning: listening beyond loopback over plain HTTP: put a TLS proxy in front",
            );
        }
        let stop = shutdown_signal();
        say(err, &format!("listening on http://{local}"));
        match server.serve(listener, stop).await {
            Ok(()) => {
                say(err, "stopped");
                ExitCode::SUCCESS
            }
            Err(error) => failed(err, &format!("the server failed: {}", error.kind())),
        }
    })
}

/// A client for the admin commands, or the exit code that says why not. With `workspace` it works
/// under `/v1/workspaces/{workspace}` (D140); without, as the caller's own workspace.
pub(crate) fn client(
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    url: &str,
    token_stdin: bool,
    workspace: Option<&str>,
) -> Result<UserClient, ExitCode> {
    // Checked before anything is read or sent.
    let workspace = workspace
        .map(WorkspaceName::new)
        .transpose()
        .map_err(|error| usage(err, &format!("--workspace: {error}")))?;
    let url = orchestrator_url(url).map_err(|message| usage(err, &message))?;
    let token = admin_token(store, &url, token_stdin, &mut crate::login::stdin_line)
        .map_err(|message| failed(err, &message))?;
    let client = UserClient::new(&url, &token).map_err(|error| usage(err, &error.to_string()))?;
    Ok(match workspace {
        Some(workspace) => client.with_workspace(workspace),
        None => client,
    })
}

pub(crate) fn current_thread() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()
}

fn create(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: &CreateArgs,
    store: &dyn CredentialStore,
) -> ExitCode {
    let ttl = match (&args.expires, args.kind) {
        (Some(_), Kind::User) => {
            return usage(err, "--expires only applies to registration tokens");
        }
        (Some(span), Kind::Registration) => match seconds(span) {
            Ok(seconds) => Some(seconds),
            Err(message) => return usage(err, &message),
        },
        (None, _) => None,
    };
    if args.admin && args.kind != Kind::User {
        return usage(err, "--admin only applies to user tokens");
    }
    let client = match client(
        err,
        store,
        &args.orchestrator,
        args.token_stdin,
        args.workspace.as_deref(),
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    let made = runtime.block_on(async {
        match args.kind {
            Kind::User => client.create_token(&args.label, args.admin).await,
            Kind::Registration => client.create_registration_token(&args.label, ttl).await,
        }
    });
    match made {
        Ok(token) => {
            say(
                err,
                &format!("created {} token {} (shown once)", token.kind, token.id),
            );
            let _ = writeln!(out, "{}", token.token);
            ExitCode::SUCCESS
        }
        Err(error) => failed(err, &format!("the orchestrator refused: {error}")),
    }
}

fn revoke(err: &mut dyn Write, args: &RevokeArgs, store: &dyn CredentialStore) -> ExitCode {
    let client = match client(
        err,
        store,
        &args.orchestrator,
        args.token_stdin,
        args.workspace.as_deref(),
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    match runtime.block_on(client.revoke_token(&args.id)) {
        Ok(()) => {
            say(err, &format!("revoked token {}", args.id));
            ExitCode::SUCCESS
        }
        Err(error) => failed(err, &format!("the orchestrator refused: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_are_numbers_with_a_unit() {
        assert_eq!(seconds("90s"), Ok(90));
        assert_eq!(seconds("30m"), Ok(1_800));
        assert_eq!(seconds("2h"), Ok(7_200));
        assert_eq!(seconds("7d"), Ok(604_800));
        for bad in ["", "m", "0m", "5", "1w", "-1h", "1.5h"] {
            assert!(seconds(bad).is_err(), "{bad}");
        }
    }
}
