//! Fogón daemon: the local API the CLI and the desktop app will use.
//!
//! Driving adapter (D26). Part C1 of the local API: the server, its security envelope, `health`
//! and `kitchen` (ADR 0015).

mod app;
mod approvals;
mod brigade;
mod chat;
mod connection;
mod engine;
mod events;
mod factory_file;
mod line;
mod pass;
mod query;
mod setup;
mod sse;
mod store;

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use fogon_core::factory::application::{
    BrigadePack, CredentialKey, Environment, FactorySourceError, LoadFactoryError,
    WorkflowTemplate, load_factory, resolve_token, sync_scope,
};
use fogon_core::factory::domain::{Factory, Role, Timestamp};
use fogon_core::metrics::domain::{CostRules, StageRules};
use fogon_core::pass::domain::{Gate, github_repo};
use fogon_core::shared::domain::{Name, Secret};
use fogon_multica::{MulticaOrchestrator, destination_of, normalize_base_url};
use fogon_sqlite::{SqliteStateStore, resolve_state_path};
use fogon_yaml::{EmbeddedBrigadePack, YamlFactoryFile};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Notify, watch};

use crate::app::{App, CONTRACT_VERSION, router};
use crate::approvals::AgentsSetup;
use crate::brigade::Brigade;
use crate::connection::{Connection, remove};
use crate::engine::{Engine, Routing};
use crate::events::EventLog;
use crate::pass::PassSetup;

/// How long the daemon waits for the server to drain after the stop signal.
const STOP_BACKSTOP: Duration = Duration::from_secs(5);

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
    /// Brasa's memory database, read-only (default `$FOGON_MEMORY_PATH`, then
    /// `~/.fogon/brasa/memory.db`).
    #[arg(long)]
    memory: Option<PathBuf>,
    /// The port to listen on; `0` lets the system pick one.
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// Seconds between collector cycles, 5 to 600.
    #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u32).range(5..=600))]
    poll_interval: u32,
    /// The agents' install directory (`<agents-home>/.fogon`): where their `policy.json` files are.
    /// The approval cards match the guard's error text, which names it.
    #[arg(long, value_parser = parse_absolute)]
    agents_dir: Option<String>,
    /// The guard executable the agents' hooks run, as their `settings.json` names it.
    #[arg(long, value_parser = parse_absolute)]
    agents_guard: Option<String>,
    /// The agents' user: "Always allow" shows `sudo -u <user> -H fogon permissions install`.
    #[arg(long, default_value = "fogon", value_parser = parse_user)]
    agents_user: String,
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

/// An absolute path made of the characters the hook's command line carries unquoted.
fn parse_absolute(value: &str) -> Result<String, String> {
    let plain = value.len() > 1
        && value.starts_with('/')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b));
    if plain {
        Ok(value.to_owned())
    } else {
        Err(format!(
            "'{value}' is not an absolute path of letters, digits and / . _ -"
        ))
    }
}

/// A user name as the system accepts it, so the command shown can be pasted as it is.
fn parse_user(value: &str) -> Result<String, String> {
    let valid = (1..=32).contains(&value.len())
        && value.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b));
    if valid {
        Ok(value.to_owned())
    } else {
        Err(format!("'{value}' is not a user name"))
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

/// Loads the factory and reads its Multica token; `None` when there is no file (setup mode).
fn load(config: &Path) -> Result<Option<(Factory, Secret)>, String> {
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
    let token = resolve_token(
        settings.token(),
        &key,
        &destination_of(&base_url),
        store::open().as_ref(),
    )
    .map_err(|error| error.to_string())?;
    Ok(Some((factory, token.secret)))
}

/// The collector's engine: the adapter for the file's orchestrator, on the state.
fn engine(
    factory: &Factory,
    token: &Secret,
    state: SqliteStateStore,
    events: Arc<EventLog>,
    (file, agents): (&Path, AgentsSetup),
) -> Result<Engine, String> {
    let settings = factory.orchestrator();
    let base_url = normalize_base_url(settings.url())
        .map_err(|problem| format!("orchestrator.url is invalid: {problem}"))?;
    let orchestrator = MulticaOrchestrator::new(&base_url, token.expose(), settings.workspace())
        .map_err(|error| format!("orchestrator settings are invalid: {error}"))?;
    let scope = sync_scope(&orchestrator.destination(), settings.workspace())
        .map_err(|error| error.to_string())?;
    let template = EmbeddedBrigadePack
        .workflow_template()
        .map_err(|error| error.to_string())?;
    let stages = StageRules::from_template(&template, Timestamp(0));
    let costing = CostRules::from_factory(factory);
    let setup = pass_setup(factory, &template);
    let routing = Routing {
        factory: factory.clone(),
        template,
        file: Some((file.to_path_buf(), agents)),
    };
    Ok(Engine::new(
        state,
        orchestrator,
        scope,
        (stages, costing, roster(factory), setup, routing),
        events,
    ))
}

/// What the pass needs of the factory: the gate steps of the workflow (a step with a return
/// status and a handler) and each project's repositories on GitHub as `owner/name`.
fn pass_setup(factory: &Factory, template: &WorkflowTemplate) -> PassSetup {
    let gates = template
        .steps
        .iter()
        .filter(|step| step.back_status_key.is_some() && step.status_key != "ready_for_human")
        .filter_map(|step| {
            Some(Gate {
                status_key: step.status_key.clone(),
                role: step.handler?,
            })
        })
        .collect();
    let repos = factory
        .projects()
        .iter()
        .map(|project| {
            let repos = project
                .repos
                .iter()
                .filter_map(|repo| github_repo(&repo.url))
                .collect();
            (project.name.as_str().to_owned(), repos)
        })
        .collect();
    let mut backs = HashMap::new();
    for step in &template.steps {
        if let Some(back) = &step.back_status_key {
            backs
                .entry(step.status_key.clone())
                .or_insert_with(|| back.clone());
        }
    }
    PassSetup {
        gates,
        repos,
        backs,
    }
}

/// Each project with the name of its Chief of Staff agent: the first of its team with that role.
fn roster(factory: &Factory) -> Vec<(String, Option<String>)> {
    factory
        .projects()
        .iter()
        .map(|project| {
            let cos = project
                .team
                .iter()
                .find(|member| {
                    factory
                        .agents()
                        .iter()
                        .any(|agent| agent.name == **member && agent.role == Role::ChiefOfStaff)
                })
                .map(|member| member.as_str().to_owned());
            (project.name.as_str().to_owned(), cos)
        })
        .collect()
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

/// Brasa's database: `--memory`, else `$FOGON_MEMORY_PATH`, else `~/.fogon/brasa/memory.db`.
fn memory_path(chosen: Option<PathBuf>, home: &Path) -> PathBuf {
    chosen
        .or_else(|| {
            std::env::var_os("FOGON_MEMORY_PATH")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| home.join(".fogon/brasa/memory.db"))
}

/// Starts in the order of the spec: options, factory, token, state, bind, connection file, serve.
#[allow(clippy::too_many_lines)] // the startup, in order
async fn run(cli: Cli) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let Cli {
        config,
        state,
        memory,
        port,
        poll_interval,
        agents_dir,
        agents_guard,
        agents_user,
        allow_origins,
    } = cli;
    let config = locate(config, &home);
    let loaded = load(&config)?;
    let defaults = AgentsSetup::default();
    let agents = AgentsSetup {
        dir: agents_dir.unwrap_or(defaults.dir),
        guard: agents_guard.unwrap_or(defaults.guard),
        user: agents_user,
    };
    let state_path = resolve_state_path(
        state,
        std::env::var_os("FOGON_STATE_PATH"),
        Some(home.clone()),
    )
    .map_err(|error| error.to_string())?;
    let state = SqliteStateStore::open(&state_path)
        .await
        .map_err(|error| error.to_string())?;
    let events = Arc::new(EventLog::new()?);
    let (stop_tx, stop_rx) = watch::channel(false);
    let engine = loaded
        .as_ref()
        .map(|(factory, token)| engine(factory, token, state, events.clone(), (&config, agents)))
        .transpose()?
        .map(Arc::new);
    let factory = loaded.map(|(factory, _)| factory);
    let memory = memory_path(memory, &home);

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
        brigade: factory.clone().map(|factory| Brigade::new(factory, memory)),
        engine: engine.clone(),
        events,
        stop: stop_rx,
        factory: factory.map(Arc::new),
        home: std::fs::canonicalize(&home).ok(),
        doctor_lock: tokio::sync::Mutex::new(()),
        check_lock: tokio::sync::Mutex::new(()),
    });
    let every = Duration::from_secs(u64::from(poll_interval));
    let tasks = engine.map(|engine| {
        (
            tokio::spawn(engine.chat().clone().run(every)),
            tokio::spawn(engine.collect_forever(every)),
        )
    });
    let served = serve(listener, app, stop, stop_tx).await;
    if let Some((poller, collector)) = tasks {
        poller.abort();
        collector.abort();
    }
    remove(&file, &connection.token);
    served.map_err(|error| error.to_string())
}

/// Serves until `stop` resolves. Then it tells every open stream to end and lets the server
/// drain. A stream that does not end must not keep the daemon (and the token in its file)
/// alive: `STOP_BACKSTOP` after the signal the daemon stops waiting.
async fn serve(
    listener: TcpListener,
    app: Arc<App>,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
    streams: watch::Sender<bool>,
) -> std::io::Result<()> {
    let signalled = Arc::new(Notify::new());
    let announce = signalled.clone();
    let shutdown = async move {
        stop.await;
        let _ = streams.send(true);
        announce.notify_one();
    };
    let server = std::future::IntoFuture::into_future(
        axum::serve(listener, router(app)).with_graceful_shutdown(shutdown),
    );
    tokio::select! {
        result = server => result,
        () = async {
            signalled.notified().await;
            tokio::time::sleep(STOP_BACKSTOP).await;
        } => Ok(()),
    }
}
