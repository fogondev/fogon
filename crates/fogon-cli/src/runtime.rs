//! `fogon runtime`: registers this machine as a runtime of an orchestrator and serves it (D117,
//! D129). The runtime only ever calls out: it listens on no port. Its token lives in the keychain;
//! `~/.fogon/runtime.json` holds what is not secret (which orchestrator, which name).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Args, Subcommand, ValueEnum};
use fogon_app::{
    Placement, ProductionSetup, RuntimeParts, RuntimeSettings, build_remote_runtime,
    production_runtime, register_runtime,
};
use fogon_core::factory::application::CredentialStore;
use fogon_core::shared::domain::Secret;
use fogon_core::work::domain::HEARTBEAT_MS;
use fogon_launcher::config::SandboxConfig;
use fogon_launcher::{DockerLauncher, HostLauncher, SbxLauncher};
use fogon_orchestrator_client::{RuntimeSpec, server_version};
use serde_json::{Value, json};

use crate::orchestrator::{
    keep, keychain_problem, orchestrator_url, runtime_key, shutdown_signal, test_time_scale,
    token_from_stdin,
};
use crate::say;

/// Exit code of a usage error.
const USAGE: u8 = 2;

/// `fogon runtime`.
#[derive(Debug, Args)]
pub(crate) struct RuntimeArgs {
    #[command(subcommand)]
    command: RuntimeCommand,
}

#[derive(Debug, Subcommand)]
enum RuntimeCommand {
    /// Register this machine as a runtime of an orchestrator.
    ///
    /// Trades a one-time registration token (`fogon orchestrator token create --kind registration`,
    /// read from one line of stdin with `--token-stdin`) for the runtime's own token, which goes to
    /// the system keychain and is never printed or written to a file. Remembers the orchestrator
    /// and the name in `~/.fogon/runtime.json` (no secret). Exit code 0 when registered, 1 when the
    /// orchestrator or the keychain refused, 2 on a usage error.
    Register(RegisterArgs),
    /// Run the runtime: claim runs from the orchestrator and run each one's agent, until SIGTERM or
    /// SIGINT.
    ///
    /// Connects out to the registered orchestrator (or `--orchestrator`) with the token of the
    /// keychain; it opens no listening port. The agent is Claude Code, in `--launcher` `host` (a
    /// plain process), `sbx` (the project's Docker Sandbox, named by `--sandbox`) or `docker` (one
    /// hardened container per run from `--image`, for servers without KVM).
    Serve(Box<ServeArgs>),
    /// Show what this machine is registered as and whether the orchestrator answers.
    ///
    /// Never prints a token. Exit code 0 when registered with its token in the keychain, 1
    /// otherwise.
    Status,
}

/// Where the agent runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Launcher {
    /// The project's Docker Sandboxes microVM.
    Sbx,
    /// A plain process on this machine (the guard hook is the only control: development, tests).
    Host,
    /// A hardened container of its own per run (servers without KVM), from `--image`.
    Docker,
}

impl Launcher {
    fn name(self) -> &'static str {
        match self {
            Self::Sbx => "sbx",
            Self::Host => "host",
            Self::Docker => "docker",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        match name {
            "sbx" => Some(Self::Sbx),
            "host" => Some(Self::Host),
            "docker" => Some(Self::Docker),
            _ => None,
        }
    }
}

#[derive(Debug, Args)]
struct RegisterArgs {
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    orchestrator: String,
    /// The runtime's name: unique in the orchestrator.
    #[arg(long)]
    name: String,
    /// A label runs can ask for. Repeatable.
    #[arg(long = "label", value_name = "LABEL")]
    labels: Vec<String>,
    /// Where the agents run.
    #[arg(long, value_enum, default_value = "sbx")]
    launcher: Launcher,
    /// Runs at once.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=64))]
    capacity: u32,
    /// Read the registration token from one line of standard input (required: it is never an
    /// argument).
    #[arg(long)]
    token_stdin: bool,
}

#[derive(Debug, Args)]
struct ServeArgs {
    /// The orchestrator (default: the one this machine registered with).
    #[arg(long, value_name = "URL")]
    orchestrator: Option<String>,
    /// The runtime's name (default: the registered one).
    #[arg(long)]
    name: Option<String>,
    /// Where the agents run (default: the registered launcher).
    #[arg(long, value_enum)]
    launcher: Option<Launcher>,
    /// The `claude` program the agents run (default: `claude` on the launcher's `PATH`).
    #[arg(long, value_name = "PATH")]
    claude_program: Option<String>,
    /// The sandbox of the project, for `--launcher sbx` (for example `fogon-fogon`).
    #[arg(long, value_name = "NAME")]
    sandbox: Option<String>,
    /// The runtime's root: the workspaces live under `<DIR>/work` (default `~/.fogon`).
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// A variable of this process the agents inherit (a provider credential). Repeatable.
    #[arg(long = "pass-env", value_name = "NAME")]
    pass_env: Vec<String>,
    /// The agent image, for `--launcher docker` (`deploy/agent.Dockerfile`).
    #[arg(long, value_name = "IMAGE", default_value = DEFAULT_AGENT_IMAGE)]
    image: String,
    /// `--launcher docker`: the container runtime (`runsc` for gVisor).
    #[arg(long, value_name = "NAME")]
    docker_runtime: Option<String>,
    /// `--launcher docker`: the network of the containers (default: Docker's bridge).
    #[arg(long, value_name = "NAME", default_value = "bridge")]
    docker_network: String,
    /// `--launcher docker`: CPUs of each container.
    #[arg(long, value_name = "N", default_value = "2")]
    docker_cpus: String,
    /// `--launcher docker`: memory of each container (`4g`).
    #[arg(long, value_name = "SIZE", default_value = "4g")]
    docker_memory: String,
    /// `--launcher docker`: processes of each container.
    #[arg(long, value_name = "N", default_value_t = 512, value_parser = clap::value_parser!(u32).range(16..=65536))]
    docker_pids: u32,
    /// `--launcher docker`: `UID` or `UID:GID` (digits) of the agent inside (default: the image's
    /// own user).
    #[arg(long, value_name = "UID[:GID]")]
    docker_user: Option<String>,
    /// `--launcher docker`: base name of the login volumes; each project mounts its own,
    /// `<BASE>-<project>`, at `~/.claude`. `none` mounts no login (use `--pass-env
    /// ANTHROPIC_API_KEY`).
    #[arg(long, value_name = "BASE", default_value = "fogon-agent-login")]
    docker_login_volume: String,
    /// The address the tool gateway listens on. For `--launcher docker` on Linux it defaults to the
    /// gateway of Docker's bridge (found with `docker network inspect`); never `0.0.0.0`. Other
    /// launchers and macOS listen on the loopback.
    #[arg(long, value_name = "ADDRESS")]
    gateway_bind: Option<std::net::IpAddr>,
}

/// The agent image `fogon runtime serve --launcher docker` runs when `--image` is not given.
const DEFAULT_AGENT_IMAGE: &str = "fogon-agent:latest";

/// The non-secret record of a registration.
struct Registered {
    orchestrator: String,
    name: String,
    launcher: String,
    labels: Vec<String>,
    capacity: u32,
}

impl Registered {
    fn to_json(&self) -> Value {
        json!({
            "orchestrator": self.orchestrator,
            "name": self.name,
            "launcher": self.launcher,
            "labels": self.labels,
            "capacity": self.capacity,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            orchestrator: value.get("orchestrator")?.as_str()?.to_owned(),
            name: value.get("name")?.as_str()?.to_owned(),
            launcher: value.get("launcher")?.as_str()?.to_owned(),
            labels: value
                .get("labels")?
                .as_array()?
                .iter()
                .filter_map(|label| label.as_str().map(str::to_owned))
                .collect(),
            capacity: u32::try_from(value.get("capacity")?.as_u64()?).ok()?,
        })
    }
}

fn record_path(home: &Path) -> PathBuf {
    home.join(".fogon").join("runtime.json")
}

fn load(home: &Path) -> Option<Registered> {
    let text = std::fs::read_to_string(record_path(home)).ok()?;
    Registered::from_json(&serde_json::from_str(&text).ok()?)
}

/// What the commands need from the process.
pub(crate) struct Env<'a> {
    pub(crate) home: Option<PathBuf>,
    pub(crate) store: &'a dyn CredentialStore,
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: RuntimeArgs,
    env: Env<'_>,
) -> ExitCode {
    let Some(home) = env.home else {
        return failed(err, "cannot tell where home is: set HOME");
    };
    match args.command {
        RuntimeCommand::Register(args) => register(err, &args, &home, env.store),
        RuntimeCommand::Serve(args) => serve(err, &args, &home, env.store),
        RuntimeCommand::Status => status(out, err, &home, env.store),
    }
}

fn failed(err: &mut dyn Write, message: &str) -> ExitCode {
    say(err, &format!("error: {message}"));
    ExitCode::FAILURE
}

fn usage(err: &mut dyn Write, message: &str) -> ExitCode {
    say(err, &format!("error: {message}"));
    ExitCode::from(USAGE)
}

fn current_thread() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()
}

fn register(
    err: &mut dyn Write,
    args: &RegisterArgs,
    home: &Path,
    store: &dyn CredentialStore,
) -> ExitCode {
    let url = match orchestrator_url(&args.orchestrator) {
        Ok(url) => url,
        Err(message) => return usage(err, &message),
    };
    if !args.token_stdin {
        return usage(
            err,
            "the registration token is read from standard input: pass --token-stdin",
        );
    }
    let token = match token_from_stdin(&mut crate::login::stdin_line) {
        Ok(token) => token,
        Err(message) => return usage(err, &message),
    };
    // The keychain must work before the one-time token is spent.
    let key = runtime_key(&args.name, &url);
    if let Err(error) = store.get(&key) {
        return failed(
            err,
            &format!(
                "the keychain is not usable: {}: nothing was registered",
                keychain_problem(store, error)
            ),
        );
    }
    let spec = RuntimeSpec {
        name: args.name.clone(),
        labels: args.labels.clone(),
        providers: vec![fogon_claude_code::PROVIDER.to_owned()],
        launchers: vec![args.launcher.name().to_owned()],
        capacity: args.capacity,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    let registration = match runtime.block_on(register_runtime(&url, &token, &spec)) {
        Ok(registration) => registration,
        Err(error) => return failed(err, &format!("registration failed: {error}")),
    };
    if let Err(problem) = keep(store, &key, registration.token.expose()) {
        return failed(
            err,
            &format!(
                "registered as {} but the token could not be kept ({problem}): ask an admin to \
                 revoke the runtime and register again",
                registration.name
            ),
        );
    }
    let record = Registered {
        orchestrator: url.clone(),
        name: registration.name.clone(),
        launcher: args.launcher.name().to_owned(),
        labels: args.labels.clone(),
        capacity: args.capacity,
    };
    if let Err(message) = write_record(home, &record) {
        return failed(err, &message);
    }
    say(
        err,
        &format!(
            "registered runtime {} ({}) with {url}; its token is in {}",
            registration.name,
            registration.runtime_id,
            store.name()
        ),
    );
    ExitCode::SUCCESS
}

fn write_record(home: &Path, record: &Registered) -> Result<(), String> {
    let path = record_path(home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {}", parent.display(), error.kind()))?;
    }
    std::fs::write(&path, format!("{}\n", record.to_json()))
        .map_err(|error| format!("cannot write {}: {}", path.display(), error.kind()))
}

fn serve(
    err: &mut dyn Write,
    args: &ServeArgs,
    home: &Path,
    store: &dyn CredentialStore,
) -> ExitCode {
    let saved = load(home);
    let Some(url) = args
        .orchestrator
        .clone()
        .or_else(|| saved.as_ref().map(|saved| saved.orchestrator.clone()))
    else {
        return failed(
            err,
            "this machine is not registered: run `fogon runtime register` or pass --orchestrator",
        );
    };
    let url = match orchestrator_url(&url) {
        Ok(url) => url,
        Err(message) => return usage(err, &message),
    };
    let Some(name) = args
        .name
        .clone()
        .or_else(|| saved.as_ref().map(|saved| saved.name.clone()))
    else {
        return failed(err, "the runtime has no name: pass --name");
    };
    let launcher = args
        .launcher
        .or_else(|| {
            saved
                .as_ref()
                .and_then(|saved| Launcher::parse(&saved.launcher))
        })
        .unwrap_or(Launcher::Sbx);
    let token = match runtime_token(store, &name, &url) {
        Ok(token) => token,
        Err(message) => return failed(err, &message),
    };
    let parts = match parts(args, home, launcher, &name) {
        Ok(parts) => parts,
        Err(message) => return usage(err, &message),
    };
    let mut settings = RuntimeSettings::new(&name);
    if let Some(saved) = &saved {
        settings.labels.clone_from(&saved.labels);
        settings.slots = saved.capacity;
    }
    settings.heartbeat_every =
        Duration::from_millis(HEARTBEAT_MS.unsigned_abs()) / test_time_scale();
    settings.report = Arc::new(|line| {
        let _ = writeln!(std::io::stderr(), "runtime: {line}");
    });
    let Ok(tokio) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return failed(err, "cannot start the async runtime");
    };
    tokio.block_on(async {
        if launcher == Launcher::Docker
            && let Ok(docker) = docker(args, home, &name, &args_root(args, home))
        {
            // Containers a crashed runtime left running under dockerd (`--rm` ends with the client).
            docker.reap().await;
        }
        let handle = match build_remote_runtime(&url, token.expose(), parts, settings) {
            Ok(handle) => handle,
            Err(error) => return usage(err, &error.to_string()),
        };
        let stop = shutdown_signal();
        say(err, &format!("runtime {name} serving {url}"));
        stop.await;
        handle.stop().await;
        say(err, "stopped");
        ExitCode::SUCCESS
    })
}

/// The runtime's token from the keychain.
fn runtime_token(store: &dyn CredentialStore, name: &str, url: &str) -> Result<Secret, String> {
    match store.get(&runtime_key(name, url)) {
        Ok(Some(secret)) => Ok(secret),
        Ok(None) => Err(format!(
            "no token for runtime {name} in the keychain: run `fogon runtime register`"
        )),
        Err(error) => Err(format!(
            "the keychain could not be read: {}",
            keychain_problem(store, error)
        )),
    }
}

/// The adapters the agents run with, built by the same production builder `fogond` uses: the
/// launcher, Claude Code with the guard hook and the tool configuration, the workspace and the
/// per-run tool gateway.
fn parts(
    args: &ServeArgs,
    home: &Path,
    launcher: Launcher,
    name: &str,
) -> Result<RuntimeParts, String> {
    let root = args_root(args, home);
    let placement = match launcher {
        Launcher::Host => Placement::Host(HostLauncher {
            pass_env: args.pass_env.clone(),
            ..HostLauncher::default()
        }),
        Launcher::Sbx => Placement::SbxFixed(Box::new(sbx(args, home)?)),
        Launcher::Docker => Placement::Docker(Box::new(docker(args, home, name, &root)?)),
    };
    let mut setup = ProductionSetup::new(home.to_path_buf(), placement, 1);
    name.clone_into(&mut setup.name);
    setup.root = Some(root);
    setup.gateway_port = 0;
    setup.gateway_bind = args.gateway_bind;
    if let Some(program) = &args.claude_program {
        program.clone_into(&mut setup.claude.program);
    }
    let (parts, _) = production_runtime(&setup).map_err(|error| error.to_string())?;
    Ok(parts)
}

fn args_root(args: &ServeArgs, home: &Path) -> PathBuf {
    args.root.clone().unwrap_or_else(|| home.join(".fogon"))
}

fn docker(
    args: &ServeArgs,
    home: &Path,
    name: &str,
    root: &Path,
) -> Result<DockerLauncher, String> {
    let mut launcher = DockerLauncher::new(&args.image, home.join(".fogon/run/exec-env"), home);
    launcher.runtime_name = Some(name.to_owned());
    launcher.workspace_root = Some(root.to_path_buf());
    launcher.runtime.clone_from(&args.docker_runtime);
    launcher.user.clone_from(&args.docker_user);
    launcher.network.clone_from(&args.docker_network);
    launcher.cpus.clone_from(&args.docker_cpus);
    launcher.memory.clone_from(&args.docker_memory);
    launcher.pids_limit = args.docker_pids;
    launcher.pass_env.clone_from(&args.pass_env);
    launcher.login_volume =
        Some(args.docker_login_volume.clone()).filter(|volume| volume != "none");
    launcher.validate()?;
    Ok(launcher)
}

fn sbx(args: &ServeArgs, home: &Path) -> Result<SbxLauncher, String> {
    let sandbox = args
        .sandbox
        .clone()
        .ok_or("--launcher sbx needs --sandbox <NAME> (the project's sandbox)")?;
    let config =
        SandboxConfig::load(&home.join(".fogon/sandbox.yaml"), home).map_err(|error| error.0)?;
    Ok(SbxLauncher {
        program: fogon_launcher::sbx_program(),
        sandbox,
        workspaces: config.workspaces.clone(),
        env_dir: home.join(".fogon/run/exec-env"),
        home: home.to_path_buf(),
        env_file: Some(config.env_file.clone()),
        pass_env: config.pass_env,
    })
}

fn status(
    out: &mut dyn Write,
    err: &mut dyn Write,
    home: &Path,
    store: &dyn CredentialStore,
) -> ExitCode {
    let Some(saved) = load(home) else {
        return failed(
            err,
            "this machine is not registered as a runtime: run `fogon runtime register`",
        );
    };
    let stored = matches!(
        store.get(&runtime_key(&saved.name, &saved.orchestrator)),
        Ok(Some(_))
    );
    say(out, &format!("runtime: {}", saved.name));
    say(out, &format!("orchestrator: {}", saved.orchestrator));
    say(out, &format!("launcher: {}", saved.launcher));
    say(out, &format!("capacity: {}", saved.capacity));
    say(
        out,
        &format!(
            "token: {}",
            if stored {
                "stored in the keychain"
            } else {
                "missing from the keychain"
            }
        ),
    );
    let reachable = current_thread()
        .map(|runtime| runtime.block_on(server_version(&saved.orchestrator)))
        .is_some_and(|answer| answer.is_ok());
    say(
        out,
        &format!(
            "orchestrator answers: {}",
            if reachable { "yes" } else { "no" }
        ),
    );
    if stored {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
