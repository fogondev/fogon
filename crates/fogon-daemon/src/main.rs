//! Fogón daemon: the local API the CLI and the desktop app will use.
//!
//! Driving adapter (D26). Part C1 of the local API: the server, its security envelope, `health`
//! and `kitchen` (ADR 0015).

mod app;
mod connection;
mod store;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use fogon_core::factory::application::{
    CredentialKey, Environment, FactorySourceError, LoadFactoryError, load_factory, resolve_token,
};
use fogon_core::factory::domain::Factory;
use fogon_core::shared::domain::Name;
use fogon_multica::{destination_of, normalize_base_url};
use fogon_sqlite::{SqliteStateStore, resolve_state_path};
use fogon_yaml::YamlFactoryFile;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

use crate::app::{App, CONTRACT_VERSION, router};
use crate::connection::{Connection, remove};

/// Fogón daemon: the local API the CLI and the desktop app will use.
#[derive(Debug, Parser)]
#[command(name = "fogond", version, about)]
struct Cli {
    /// The factory file (default `./factory.yaml`, then `~/.fogon/factory.yaml`).
    #[arg(long)]
    config: Option<PathBuf>,
    /// The state database (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`).
    #[arg(long)]
    state: Option<PathBuf>,
    /// The memory repo working copy (read by later parts).
    #[arg(long)]
    memory: Option<PathBuf>,
    /// The port to listen on; `0` lets the system pick one.
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// Seconds between collector cycles, 5 to 600.
    #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u32).range(5..=600))]
    poll_interval: u32,
    /// An origin besides the desktop app's that may call the API (`scheme://host[:port]`).
    #[arg(long = "allow-origin", value_parser = parse_origin)]
    allow_origins: Vec<String>,
}

/// An exact origin: a scheme, `://`, a host and an optional port; nothing else.
fn parse_origin(value: &str) -> Result<String, String> {
    let bad = || format!("'{value}' is not an origin like https://example.com[:port]");
    let (scheme, rest) = value.split_once("://").ok_or_else(bad)?;
    let scheme_ok = !scheme.is_empty()
        && scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c));
    let rest_ok = !rest.is_empty()
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.:[]".contains(c));
    if scheme_ok && rest_ok {
        Ok(value.to_owned())
    } else {
        Err(bad())
    }
}

/// The process environment, as the `Environment` port.
struct ProcessEnvironment;

impl Environment for ProcessEnvironment {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return fail(&format!("cannot start the runtime: {error}")),
    };
    match runtime.block_on(run(cli)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => fail(&message),
    }
}

fn fail(message: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "error: {message}");
    ExitCode::FAILURE
}

/// The file to load: `--config`, else `./factory.yaml`, else `~/.fogon/factory.yaml` when present.
fn locate(explicit: Option<PathBuf>, home: &Path) -> PathBuf {
    if let Some(path) = explicit {
        return path;
    }
    let local = PathBuf::from("factory.yaml");
    let machine = home.join(".fogon").join("factory.yaml");
    if !local.exists() && machine.exists() {
        machine
    } else {
        local
    }
}

/// Loads the factory and proves its Multica token can be had; `None` when there is no file
/// (setup mode). The token itself is dropped: C1 never calls Multica.
fn load(config: &Path) -> Result<Option<Factory>, String> {
    let factory = match load_factory(&YamlFactoryFile::new(config), &ProcessEnvironment) {
        Ok(factory) => factory,
        Err(LoadFactoryError::Source(FactorySourceError::NotFound { .. })) => return Ok(None),
        Err(LoadFactoryError::Source(error)) => return Err(error.to_string()),
        Err(LoadFactoryError::Invalid(issues)) => {
            let lines: Vec<String> = issues.iter().map(ToString::to_string).collect();
            return Err(format!("{}: {}", config.display(), lines.join("; ")));
        }
    };
    let settings = factory.orchestrator();
    let base_url = normalize_base_url(settings.url())
        .map_err(|problem| format!("orchestrator.url is invalid: {problem}"))?;
    let key = CredentialKey::orchestrator(&base_url);
    resolve_token(
        settings.token(),
        &key,
        &destination_of(&base_url),
        store::open().as_ref(),
    )
    .map_err(|error| error.to_string())?;
    Ok(Some(factory))
}

/// The body of `GET /v1/kitchen`, in file order.
fn kitchen(factory: &Factory) -> Value {
    let orchestrator = factory.orchestrator();
    json!({
        "orchestrator": {
            "kind": "multica",
            "url": orchestrator.url(),
            "workspace": orchestrator.workspace(),
        },
        "projects": factory.projects().iter().map(|project| json!({
            "name": project.name.as_str(),
            "repos": project.repos.iter()
                .map(|repo| json!({"url": repo.url, "home": repo.home}))
                .collect::<Vec<_>>(),
            "team": project.team.iter().map(Name::as_str).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "agents": factory.agents().iter().map(|agent| json!({
            "name": agent.name.as_str(),
            "display_name": agent.display_name,
            "role": agent.role.id(),
            "provider": agent.provider.id(),
            "runtime": agent.runtime.as_str(),
            "tagline": Value::Null,
        })).collect::<Vec<_>>(),
        "runtimes": factory.runtimes().iter().map(|runtime| json!({
            "name": runtime.name.as_str(),
            "kind": runtime.kind.id(),
            "machine": runtime.machine,
        })).collect::<Vec<_>>(),
    })
}

/// Waits for `SIGINT` or `SIGTERM`. The handlers are installed when this is called, not when the
/// future is first polled: the daemon calls it before it publishes the connection file, so a client
/// that signals as soon as the file exists never meets the default action (killed by the signal).
fn stop_signal() -> impl std::future::Future<Output = ()> {
    let handlers = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    );
    async move {
        let (Ok(mut term), Ok(mut int)) = handlers else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = term.recv() => {},
            _ = int.recv() => {},
        }
    }
}

/// Starts in the order of the spec: options, factory, token, state, bind, connection file, serve.
async fn run(cli: Cli) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let Cli {
        config,
        state,
        memory: _,
        port,
        poll_interval,
        allow_origins,
    } = cli;
    let factory = load(&locate(config, &home))?;
    let state_path = resolve_state_path(
        state,
        std::env::var_os("FOGON_STATE_PATH"),
        Some(home.clone()),
    )
    .map_err(|error| error.to_string())?;
    let _state = SqliteStateStore::open(&state_path)
        .await
        .map_err(|error| error.to_string())?;

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|error| format!("cannot listen on 127.0.0.1:{port}: {error}"))?;
    let bound = listener.local_addr().map_err(|error| error.to_string())?;
    let connection = Connection::new(bound.port())?;
    let stop = stop_signal();
    let file = connection.publish(&home).await?;

    let app = Arc::new(App {
        token: connection.token.clone(),
        port: bound.port(),
        origins: App::origins(&allow_origins),
        health: json!({
            "version": env!("CARGO_PKG_VERSION"),
            "contract_version": CONTRACT_VERSION,
            "started_at": connection.started_at,
            "pid": std::process::id(),
            "setup_mode": factory.is_none(),
            "collector": {
                "poll_interval_seconds": poll_interval,
                "last_success_at": Value::Null,
                "last_error": Value::Null,
            },
        }),
        kitchen: factory.as_ref().map(kitchen),
    });
    let served = axum::serve(listener, router(app))
        .with_graceful_shutdown(stop)
        .await;
    remove(&file, &connection.token);
    served.map_err(|error| error.to_string())
}
