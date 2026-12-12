//! Fogón daemon: the local API the CLI and the desktop app will use.
//!
//! Driving adapter (D26). Part C1 of the local API: the server, its security envelope, `health`
//! and `kitchen` (ADR 0015).

mod agent_memory;
mod agents;
mod app;
mod approvals;
mod chat;
mod connection;
mod conversations;
mod engine;
mod events;
mod factory_file;
#[cfg(test)]
mod flow_tests;
mod pass;
mod problems;
mod projects;
mod query;
mod secrets;
mod setup;
mod sse;
mod store;
mod swap;
mod sync;
#[cfg(test)]
mod testing;
mod tickets;
mod view;
mod work;
mod workspace_tickets;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use fogon_app::{
    AgentWiring, LocalNode, Placement, ProductionSetup, RuntimeParts, RuntimeSettings,
    build_local_wired, production_runtime,
};
use fogon_claude_code::ClaudeCodeConfig;
use fogon_core::chat::control::ControlApi;
use fogon_core::factory::application::{
    CredentialKey, Environment, FactorySourceError, LoadFactoryError, LoadedFactory,
    load_factory_with_folders,
};
use fogon_core::factory::domain::{Factory, LauncherKind, OrchestratorMode};
use fogon_core::metrics::domain::CostRules;
use fogon_core::shared::domain::Secret;
use fogon_core::work::application::StaticHarnessCatalog;
use fogon_launcher::HostLauncher;
use fogon_launcher::config::SandboxConfig;
use fogon_orchestrator_client::{RemoteControl, UserClient};
use fogon_sqlite::{SqliteStateStore, resolve_state_path};
use fogon_yaml::{DiskFolders, YamlFactoryFile};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Mutex, Notify, watch};

use crate::app::{App, CONTRACT_VERSION, router};
use crate::approvals::AgentsSetup;
use crate::connection::{Connection, remove};
use crate::engine::{
    DoctorSource, Engine, FactorySource, LocalWorkspaces, Reach, RemoteProbe, RemoteWorkspaces,
};
use crate::events::EventLog;
use crate::projects::{Loaded, pass_setup, roster};
use crate::swap::Swap;

/// How long the daemon waits for the server to drain after the stop signal.
const STOP_BACKSTOP: Duration = Duration::from_secs(5);

/// Fogón daemon: the local API the CLI and the desktop app will use.
#[derive(Debug, Clone, Parser)]
#[command(name = "fogond", version, about)]
struct Cli {
    /// The factory file (default `./factory.yaml`, then `~/.fogon/factory.yaml`).
    #[arg(long)]
    config: Option<PathBuf>,
    /// The state database (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`).
    #[arg(long)]
    state: Option<PathBuf>,
    /// The port to listen on; `0` lets the system pick one.
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// What the local runtime does: `factory` (default) runs it as `factory.yaml` says
    /// (`orchestrator.runtime.launcher`), `none` hosts no runtime: runs wait for one that connects.
    /// Ignored in remote mode.
    #[arg(long, default_value = "factory", value_parser = ["factory", "none"])]
    launcher: String,
    /// The `claude` program the local runtime runs.
    #[arg(long, default_value = "claude")]
    claude: String,
    /// A variable of the daemon's environment the host launcher passes on to the agent (a test's
    /// provider emulator script, say). Repeatable.
    #[arg(long = "pass-env", value_name = "NAME")]
    pass_env: Vec<String>,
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
pub(crate) struct ProcessEnvironment;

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

/// Loads the factory with the projects of the opened folders; `None` when there is no file (setup
/// mode).
fn load(config: &Path, folders: &DiskFolders) -> Result<Option<LoadedFactory>, String> {
    match load_factory_with_folders(&YamlFactoryFile::new(config), folders, &ProcessEnvironment) {
        Ok(loaded) => Ok(Some(loaded)),
        Err(LoadFactoryError::Source(FactorySourceError::NotFound { .. })) => Ok(None),
        Err(LoadFactoryError::Source(error)) => Err(error.to_string()),
        Err(LoadFactoryError::Invalid(issues)) => {
            let lines: Vec<String> = issues.iter().map(ToString::to_string).collect();
            Err(format!("{}: {}", config.display(), lines.join("; ")))
        }
    }
}

/// How the daemon reaches the orchestrator, and what it keeps alive for it.
struct Orchestration {
    control: Arc<dyn ControlApi>,
    /// The local node (the control plane and its runtime) in local mode.
    node: Option<LocalNode>,
    reach: Reach,
}

/// What builds the runtime of local mode: the production wiring from the factory, or whatever a
/// test puts in its place.
type RuntimeBuilder =
    dyn Fn(&Cli, &Factory, &Path) -> Result<(RuntimeParts, RuntimeSettings), String>;

/// The production runtime of local mode (D132): the launcher `orchestrator.runtime` names, a
/// sandbox per project for `sbx`, workspaces under `~/.local/share/fogon/work` and the per-run tool gateway.
fn production(
    cli: &Cli,
    factory: &Factory,
    home: &Path,
) -> Result<(RuntimeParts, RuntimeSettings), String> {
    let runtime = factory.orchestrator().runtime();
    let placement = match runtime.launcher {
        LauncherKind::Sbx => {
            let config = SandboxConfig::load(&home.join(".fogon").join("sandbox.yaml"), home)
                .map_err(|error| error.to_string())?;
            Placement::Sbx(Box::new(config))
        }
        LauncherKind::Host => Placement::Host(HostLauncher {
            pass_env: cli.pass_env.clone(),
            ..HostLauncher::default()
        }),
    };
    let mut setup = ProductionSetup::new(home.to_path_buf(), placement, runtime.max_concurrent);
    setup.claude = ClaudeCodeConfig {
        program: cli.claude.clone(),
        ..ClaudeCodeConfig::default()
    };
    if runtime.launcher == LauncherKind::Host {
        // Only a sandbox's network rule needs a fixed port; a host process takes any free one.
        setup.gateway_port = 0;
    }
    let (mut parts, mut settings) =
        production_runtime(&setup).map_err(|error| error.to_string())?;
    if cli.launcher == "none" {
        parts.gateway = None;
        // No provider: nothing claims, the runs wait for a runtime that connects.
        settings.providers.clear();
    }
    settings.report = Arc::new(|line| {
        let _ = writeln!(std::io::stderr(), "runtime: {line}");
    });
    Ok((parts, settings))
}

/// The token of a remote orchestrator: the environment, else the keychain (`fogon login`).
fn remote_token(base: &str) -> Result<Secret, String> {
    match std::env::var("FOGON_ORCHESTRATOR_TOKEN") {
        Ok(token) if !token.is_empty() => Ok(Secret::new(token)),
        _ => store::open()
            .get(&CredentialKey::orchestrator(base))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                "no user token for the orchestrator: run `fogon login` or set FOGON_ORCHESTRATOR_TOKEN"
                    .to_owned()
            }),
    }
}

/// Local mode: the control plane and a runtime in this process, over the same database file as the
/// rest of the state. Remote mode: the HTTP adapter over the factory's `orchestrator.url`.
async fn orchestration(
    cli: &Cli,
    factory: &Factory,
    state_path: &Path,
    home: &Path,
    runtime: &RuntimeBuilder,
) -> Result<Orchestration, String> {
    let settings = factory.orchestrator();
    if settings.mode() == OrchestratorMode::Remote {
        let url = settings
            .url()
            .ok_or("the remote orchestrator has no url in factory.yaml")?;
        let base = fogon_orchestrator_client::normalize_base_url(url)
            .map_err(|problem| format!("the orchestrator URL is invalid: {problem}"))?;
        let token = remote_token(&base)?;
        let client = UserClient::new(&base, token.expose())
            .map_err(|error| format!("the orchestrator settings are invalid: {error}"))?;
        let workspaces = UserClient::new(&base, token.expose())
            .map_err(|error| format!("the orchestrator settings are invalid: {error}"))?;
        let probe = Arc::new(RemoteProbe {
            base: base.clone(),
            client: UserClient::new(&base, token.expose())
                .map_err(|error| format!("the orchestrator settings are invalid: {error}"))?,
        });
        return Ok(Orchestration {
            control: Arc::new(RemoteControl::new(client)),
            node: None,
            reach: Reach {
                destination: base,
                doctor: DoctorSource::Remote(probe),
                workspaces: Arc::new(RemoteWorkspaces(workspaces)),
            },
        });
    }
    let (parts, settings) = runtime(cli, factory, home)?;
    let memory = home.join(".fogon").join("brasa");
    std::fs::create_dir_all(&memory)
        .map_err(|error| format!("cannot create {}: {}", memory.display(), error.kind()))?;
    let wiring = AgentWiring {
        // The prompts come from what `fogon sync` stored in each project.
        catalog: Arc::new(StaticHarnessCatalog::default()),
        memory_db: Some(memory.join("memory.db")),
        reading_outside: Vec::new(),
    };
    let node = build_local_wired(state_path, parts, settings, &wiring)
        .await
        .map_err(|error| error.to_string())?;
    // The proposals for agent memory are reviewed in the app (D146): fogond opens the same file.
    let review = fogon_brasa::open_review(&memory.join("memory.db"))
        .await
        .map_err(|error| format!("the memory database: {error}"))?;
    let workspaces = Arc::new(LocalWorkspaces(node.control_plane.clone(), Some(review)));
    Ok(Orchestration {
        control: Arc::new(node.control.clone()),
        node: Some(node),
        reach: Reach {
            destination: "this machine".to_owned(),
            doctor: DoctorSource::Local,
            workspaces,
        },
    })
}

/// The engine: the control port, the state and what the board reads from the factory.
fn engine(
    factory: &Arc<Factory>,
    (control, reach): (Arc<dyn ControlApi>, Reach),
    state: SqliteStateStore,
    (file, agents): (&Path, AgentsSetup),
    events: Arc<EventLog>,
) -> Engine {
    let costing = CostRules::from_factory(factory);
    let setup = pass_setup(factory);
    let source = FactorySource {
        factory: Swap::new(factory.clone()),
        file: Some((file.to_path_buf(), agents)),
    };
    Engine::new(
        control,
        state,
        reach,
        (costing, roster(factory), setup, source),
        events,
    )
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
#[allow(clippy::too_many_lines)] // the startup, in order
async fn run(cli: Cli) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let Cli {
        config,
        state,
        port,
        agents_dir,
        agents_guard,
        agents_user,
        allow_origins,
        ..
    } = cli.clone();
    let config = locate(config, &home);
    let folders = DiskFolders::beside(&config, 0).unwrap_or_else(|| DiskFolders::of_home(&home, 0));
    let loaded = load(&config, &folders)?;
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
    let loaded = Loaded::new(loaded);
    let mut node = None;
    let engine = match &loaded.factory {
        Some(factory) => {
            let wired = orchestration(&cli, factory, &state_path, &home, &production).await?;
            node = wired.node;
            Some(Arc::new(engine(
                factory,
                (wired.control, wired.reach),
                state,
                (&config, agents),
                events.clone(),
            )))
        }
        None => None,
    };

    // The file's projects are on the orchestrator before the first request reads them there (a
    // remote one that does not answer in time is the follower's to retry).
    if let Some(engine) = &engine {
        let _ = tokio::time::timeout(Duration::from_secs(3), engine.apply_factory()).await;
    }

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
            "setup_mode": loaded.factory.is_none(),
            "collector": {
                "last_success_at": Value::Null,
                "last_error": Value::Null,
            },
        }),
        engine: engine.clone(),
        events,
        stop: stop_rx,
        loaded: Swap::new(Arc::new(loaded)),
        config: config.clone(),
        folders: folders.path().to_owned(),
        projects_lock: Mutex::new(()),
        home: std::fs::canonicalize(&home).ok(),
        doctor_lock: tokio::sync::Mutex::new(()),
        check_lock: tokio::sync::Mutex::new(()),
    });
    let tasks = engine.map(|engine| {
        (
            tokio::spawn(engine.clone().follow()),
            tokio::spawn(engine.watch_problems()),
        )
    });
    let served = serve(listener, app, stop, stop_tx).await;
    if let Some((follower, problems)) = tasks {
        follower.abort();
        problems.abort();
    }
    if let Some(node) = node {
        node.stop().await;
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
