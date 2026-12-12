//! `fogon runtime`: registers this machine as a runtime of an orchestrator and serves it (D117,
//! D129). The runtime only ever calls out: it listens on no port. Its token lives in the keychain
//! (else a systemd credential, else a file given with `--token-file`, D143, see `credentials`);
//! `~/.fogon/runtime.json` holds what is not secret (which orchestrator, which name).

use std::io::{IsTerminal, Write};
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
use fogon_core::work::runtime::SecretOpener;
use fogon_launcher::config::SandboxConfig;
use fogon_launcher::{DockerLauncher, HostLauncher, SbxLauncher};
use fogon_orchestrator_client::{RuntimeClient, RuntimeIdentity, RuntimeSpec, server_version};
use serde_json::{Value, json};

use crate::credentials::{
    CREDENTIAL_NAME, Chain, KEY_CREDENTIAL_NAME, Source, credentials_dir_from_env, current_uid,
    resolve, resolve_key,
};
use crate::orchestrator::{
    keep, keychain_problem, orchestrator_url, runtime_identity_key, runtime_key, shutdown_signal,
    test_time_scale, token_from_stdin,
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
    /// the system keychain and is never written to a file. Without a usable keychain (a Linux server)
    /// `--save-token <PATH>` writes it to a new 0600 file instead (for `--token-file`), and `--save-token -`
    /// prints it once on standard output (not a terminal) to pipe into `systemd-creds encrypt`. Remembers the orchestrator
    /// and the name in `~/.fogon/runtime.json` (no secret). Exit code 0 when registered, 1 when the
    /// orchestrator or the keychain refused, 2 on a usage error.
    Register(RegisterArgs),
    /// Run the runtime: claim runs from the orchestrator and run each one's agent, until SIGTERM or
    /// SIGINT.
    ///
    /// Connects out to the registered orchestrator (or `--orchestrator`) with the token of the
    /// keychain, else the systemd credential `fogon-runtime-token` (`LoadCredential=` in the unit),
    /// else the file of `--token-file`; it opens no listening port. The agent is Claude Code, in `--launcher` `host` (a
    /// plain process), `sbx` (the project's Docker Sandbox, named by `--sandbox`) or `docker` (one
    /// hardened container per run from `--image`, for servers without KVM).
    Serve(Box<ServeArgs>),
    /// Give the orchestrator this runtime's public key, making one if it has none (S6, D143).
    ///
    /// For a runtime registered before secrets existed, or to rotate: it finds the private key
    /// like `serve` does (keychain, systemd credential `fogon-runtime-key`, `--key-file`), makes a
    /// new one when there is none (into the keychain, or into `--key-file` when that names a
    /// file that does not exist yet, mode 0600), and tells the orchestrator the public key. It
    /// prints the public key. Secrets encrypted to a previous key stop opening: set them again.
    /// Exit code 0 when done, 1 when it failed.
    Key(KeyArgs),
    /// Show what this machine is registered as and whether the orchestrator answers.
    ///
    /// Never prints a token. Exit code 0 when registered and its token is found (keychain, systemd
    /// credential or `--token-file`), 1 otherwise.
    Status(StatusArgs),
}

/// Where the agent runs.
/// The word a runtime adds to its launchers when the launcher cannot enforce egress.
const REDUCED_ISOLATION: &str = "reduced-isolation";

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

    /// The launchers a runtime reports when it registers: its own name and, for one that cannot
    /// hold an agent to its egress allowlist (`docker` until it has an egress proxy, `host`,
    /// which isolates nothing), [`REDUCED_ISOLATION`] next to it (S7, T3.6).
    fn reported(self) -> Vec<String> {
        let mut names = vec![self.name().to_owned()];
        if matches!(self, Self::Host | Self::Docker) {
            names.push(REDUCED_ISOLATION.to_owned());
        }
        names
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
    /// For a machine without a usable keychain: keep the runtime's own token in a NEW file (mode 0600,
    /// never overwriting one; read it later with `--token-file`), or with `-` print it once on
    /// standard output (refused on a terminal) to pipe it into `systemd-creds encrypt
    /// --name=fogon-runtime-token - <file>`. It is never stored anywhere else by `fogon`.
    #[arg(long, value_name = "PATH|-")]
    save_token: Option<PathBuf>,
    /// With `--save-token`: write the runtime's private key (for end-to-end encrypted secrets)
    /// to this new file, mode 0600, instead of the keychain. Without it, such a runtime registers
    /// with no key: run `fogon runtime key --key-file <PATH>` later.
    #[arg(long, value_name = "PATH")]
    key_file: Option<PathBuf>,
}

/// `fogon runtime key`.
#[derive(Debug, Args)]
struct KeyArgs {
    /// The file with the runtime's private key, or where to create it when it has none (mode
    /// 0600, never overwritten).
    #[arg(long, value_name = "PATH")]
    key_file: Option<PathBuf>,
    /// A file with the runtime's token, when it is not in the keychain or a systemd credential.
    #[arg(long, value_name = "PATH")]
    token_file: Option<PathBuf>,
}

/// `fogon runtime status`.
#[derive(Debug, Args)]
struct StatusArgs {
    /// A file with the runtime's token (mode 0600, owned by you), when it is not in the keychain or
    /// a systemd credential.
    #[arg(long, value_name = "PATH")]
    token_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ServeArgs {
    /// A file with the runtime's token, used only when the keychain and the systemd credential
    /// `fogon-runtime-token` have none. It must be a regular file (not a link) owned by you with
    /// mode 0600 or stricter; there is no default path. One trailing newline is ignored.
    #[arg(long, value_name = "PATH")]
    token_file: Option<PathBuf>,
    /// A file with the runtime's private key (the one `fogon runtime key` made), used only when
    /// the keychain and the systemd credential `fogon-runtime-key` have none. Same rules as
    /// `--token-file`. Without a key, a run that needs a secret fails naming it.
    #[arg(long, value_name = "PATH")]
    key_file: Option<PathBuf>,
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
        RuntimeCommand::Key(args) => key(out, err, &args, &home, env.store),
        RuntimeCommand::Status(args) => status(out, err, &args, &home, env.store),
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
    let key = runtime_key(&args.name, &url);
    // Where the token will go must work before the one-time token is spent.
    if let Err(message) = check_destination(args, store, &key, std::io::stdout().is_terminal()) {
        return failed(err, &message);
    }
    // A token file is created (empty, 0600) now, so a directory it cannot be written to, a full
    // disk or a clash with `--key-file` shows before the token is spent. Dropped unkept, it goes.
    let mut reserved = match Destination::of(args) {
        Destination::File(path) => match ReservedFile::create(path) {
            Ok(file) => Some(file),
            Err(problem) => {
                return failed(err, &format!("{problem}: nothing was registered"));
            }
        },
        Destination::Keychain | Destination::Stdout => None,
    };
    // The runtime's keypair is made and kept before the one-time token is spent.
    let identity = RuntimeIdentity::generate();
    let kept_key = match keep_identity(store, args, &url, &identity) {
        Ok(kept) => kept,
        Err(problem) => {
            return failed(
                err,
                &format!("the runtime key could not be kept ({problem}): nothing was registered"),
            );
        }
    };
    let spec = RuntimeSpec {
        public_key: kept_key.then(|| identity.recipient()),
        name: args.name.clone(),
        labels: args.labels.clone(),
        providers: vec![fogon_claude_code::PROVIDER.to_owned()],
        launchers: args.launcher.reported(),
        capacity: args.capacity,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    let registration = match runtime.block_on(register_runtime(&url, &token, &spec)) {
        Ok(registration) => registration,
        Err(error) => return failed(err, &format!("registration failed: {error}")),
    };
    if let Err(message) = deliver_token(store, args, &key, &registration, reserved.as_mut()) {
        return failed(err, &message);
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
        &registered_message(args.save_token.as_deref(), &registration, &url, store),
    );
    if !kept_key {
        say(
            err,
            "no runtime key was made (no keychain): for end-to-end encrypted secrets run \
             `fogon runtime key --key-file <PATH>`",
        );
    }
    ExitCode::SUCCESS
}

/// What `--save-token` asks for.
enum Destination<'a> {
    Keychain,
    Stdout,
    File(&'a Path),
}

impl<'a> Destination<'a> {
    fn of(args: &'a RegisterArgs) -> Self {
        match args.save_token.as_deref() {
            None => Self::Keychain,
            Some(path) if path == Path::new("-") => Self::Stdout,
            Some(path) => Self::File(path),
        }
    }
}

/// The two ways to keep a token when there is no keychain, for the messages.
const WITHOUT_KEYCHAIN: &str = "register with `--save-token /etc/fogon/runtime-token` (a new 0600 \
    file, then `--token-file`), or pipe it into systemd: `fogon runtime register ... --save-token - | \
    systemd-creds encrypt --name=fogon-runtime-token - /etc/credstore.encrypted/fogon-runtime-token` \
    (then `LoadCredentialEncrypted=fogon-runtime-token:/etc/credstore.encrypted/fogon-runtime-token` \
    in the unit)";

/// Fails, before the one-time registration token is spent, when the token could not be kept.
fn check_destination(
    args: &RegisterArgs,
    store: &dyn CredentialStore,
    key: &fogon_core::factory::application::CredentialKey,
    stdout_is_terminal: bool,
) -> Result<(), String> {
    match Destination::of(args) {
        Destination::Keychain => store.get(key).map(|_| ()).map_err(|error| {
            format!(
                "the keychain is not usable: {}: nothing was registered; without a keychain, \
                 {WITHOUT_KEYCHAIN}",
                keychain_problem(store, error)
            )
        }),
        Destination::Stdout if stdout_is_terminal => Err(
            "--save-token - refuses to print the token on a terminal: nothing was registered; \
             give a path (`--save-token /etc/fogon/runtime-token`) or pipe it: \
             `... --save-token - | systemd-creds encrypt --name=fogon-runtime-token - <file>`"
                .to_owned(),
        ),
        Destination::Stdout => Ok(()),
        Destination::File(path) => {
            if std::fs::symlink_metadata(path).is_ok() {
                return Err(format!(
                    "{} already exists and is never overwritten: nothing was registered; \
                     choose a new path",
                    path.display()
                ));
            }
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            if !parent.is_dir() {
                return Err(format!(
                    "the directory {} does not exist: nothing was registered",
                    parent.display()
                ));
            }
            Ok(())
        }
    }
}

/// Hands the runtime its own token: a new file, printed once, or into the keychain.
fn deliver_token(
    store: &dyn CredentialStore,
    args: &RegisterArgs,
    key: &fogon_core::factory::application::CredentialKey,
    registration: &fogon_orchestrator_client::Registration,
    reserved: Option<&mut ReservedFile>,
) -> Result<(), String> {
    let token = registration.token.expose();
    let lost = |problem: String| {
        format!(
            "registered as {} but the token could not be kept ({problem}): ask an admin to \
             revoke the runtime and register again",
            registration.name
        )
    };
    match Destination::of(args) {
        // The one time the token is shown: on stdout alone, so `> file` captures only it. A write
        // that fails loses it, and says so.
        Destination::Stdout => {
            show_once(token).map_err(|error| lost(format!("standard output: {}", error.kind())))
        }
        Destination::File(_) => match reserved {
            Some(file) => file.fill(token).map_err(lost),
            None => Err(lost("its file was not created".to_owned())),
        },
        Destination::Keychain => keep(store, key, token).map_err(lost),
    }
}

/// The token file of `--save-token <path>`: created new, empty and 0600 before the registration,
/// never following a link nor overwriting, and removed again unless the token was written to it.
struct ReservedFile {
    path: std::path::PathBuf,
    file: std::fs::File,
    kept: bool,
}

impl ReservedFile {
    fn create(path: &Path) -> Result<Self, String> {
        use std::fs::OpenOptions;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let file = options
            .open(path)
            .map_err(|error| format!("cannot create {}: {}", path.display(), error.kind()))?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
            kept: false,
        })
    }

    fn fill(&mut self, token: &str) -> Result<(), String> {
        writeln!(self.file, "{token}")
            .and_then(|()| self.file.sync_all())
            .map_err(|error| {
                format!(
                    "cannot write {}: {} (the file was removed)",
                    self.path.display(),
                    error.kind()
                )
            })?;
        self.kept = true;
        Ok(())
    }
}

impl Drop for ReservedFile {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Keeps the new private key where this registration says: the keychain, or `--key-file` with
/// `--save-token`. `false` when it is kept nowhere (the runtime then registers without a key).
fn keep_identity(
    store: &dyn CredentialStore,
    args: &RegisterArgs,
    url: &str,
    identity: &RuntimeIdentity,
) -> Result<bool, String> {
    match (args.save_token.is_some(), &args.key_file) {
        (false, _) => keep(
            store,
            &runtime_identity_key(&args.name, url),
            &identity.export(),
        )
        .map(|()| true),
        (true, Some(path)) => write_key_file(path, identity).map(|()| true),
        (true, None) => Ok(false),
    }
}

/// Writes a new private key file, mode 0600, refusing to overwrite one.
fn write_key_file(path: &Path, identity: &RuntimeIdentity) -> Result<(), String> {
    use std::fs::OpenOptions;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("cannot create {}: {}", path.display(), error.kind()))?;
    writeln!(file, "{}", identity.export())
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("cannot write {}: {}", path.display(), error.kind()))
}

/// The runtime's private key as `serve` and `key` find it: `None` when it has none.
fn find_identity(
    store: &dyn CredentialStore,
    key_file: Option<&Path>,
    name: &str,
    url: &str,
) -> Result<Option<RuntimeIdentity>, String> {
    let key = runtime_identity_key(name, url);
    let found = resolve_key(&Chain {
        store,
        key: &key,
        credentials_dir: credentials_dir_from_env(),
        token_file: key_file,
        current_uid: &current_uid,
    })?;
    found
        .map(|(secret, _)| RuntimeIdentity::parse(secret.expose()))
        .transpose()
}

fn key(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: &KeyArgs,
    home: &Path,
    store: &dyn CredentialStore,
) -> ExitCode {
    let Some(saved) = load(home) else {
        return failed(
            err,
            "this machine is not registered as a runtime: run `fogon runtime register`",
        );
    };
    let token = match runtime_token(
        store,
        args.token_file.as_deref(),
        &saved.name,
        &saved.orchestrator,
    ) {
        Ok((token, _)) => token,
        Err(message) => return failed(err, &message),
    };
    // A key file that does not exist yet is where a new key goes; one that does is read.
    let existing_file = args.key_file.as_deref().filter(|path| path.exists());
    let identity = match find_identity(store, existing_file, &saved.name, &saved.orchestrator) {
        Ok(Some(identity)) => identity,
        Ok(None) => {
            let identity = RuntimeIdentity::generate();
            let kept = match &args.key_file {
                Some(path) => write_key_file(path, &identity),
                None => keep(
                    store,
                    &runtime_identity_key(&saved.name, &saved.orchestrator),
                    &identity.export(),
                ),
            };
            if let Err(problem) = kept {
                return failed(
                    err,
                    &format!("the runtime key could not be kept: {problem}"),
                );
            }
            identity
        }
        Err(message) => return failed(err, &message),
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    let sent = RuntimeClient::new(&saved.orchestrator, token.expose())
        .map_err(|error| error.to_string())
        .and_then(|client| {
            runtime
                .block_on(client.put_key(&identity.recipient()))
                .map_err(|error| error.to_string())
        });
    if let Err(message) = sent {
        return failed(
            err,
            &format!("the orchestrator did not take the key: {message}"),
        );
    }
    say(out, &identity.recipient());
    say(
        err,
        &format!(
            "runtime {} has a key ({KEY_CREDENTIAL_NAME} for a systemd credential)",
            saved.name
        ),
    );
    ExitCode::SUCCESS
}

/// What `register` says when it is done.
fn registered_message(
    save_token: Option<&Path>,
    registration: &fogon_orchestrator_client::Registration,
    url: &str,
    store: &dyn CredentialStore,
) -> String {
    let who = format!(
        "registered runtime {} ({}) with {url}",
        registration.name, registration.runtime_id
    );
    match save_token {
        Some(path) if path == Path::new("-") => format!(
            "{who}; its token was printed once on standard output and is stored nowhere: encrypt \
             it (`systemd-creds encrypt --name={CREDENTIAL_NAME} - <file>`, then \
             `LoadCredentialEncrypted={CREDENTIAL_NAME}:<file>` in the unit) or keep it in a file \
             only you can read (mode 0600) and serve with `--token-file <path>`"
        ),
        Some(path) => format!(
            "{who}; its token is in {} (mode 0600): serve with `--token-file {}`",
            path.display(),
            path.display()
        ),
        None => format!("{who}; its token is in {}", store.name()),
    }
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
    let token = match runtime_token(store, args.token_file.as_deref(), &name, &url) {
        Ok((token, _)) => token,
        Err(message) => return failed(err, &message),
    };
    let identity = match find_identity(store, args.key_file.as_deref(), &name, &url) {
        Ok(identity) => identity,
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
    settings.secrets = identity.map(|identity| Arc::new(identity) as Arc<dyn SecretOpener>);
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

/// The runtime's token: the keychain, else the systemd credential, else `--token-file`.
fn runtime_token(
    store: &dyn CredentialStore,
    token_file: Option<&Path>,
    name: &str,
    url: &str,
) -> Result<(Secret, Source), String> {
    let key = runtime_key(name, url);
    resolve(
        &Chain {
            store,
            key: &key,
            credentials_dir: credentials_dir_from_env(),
            token_file,
            current_uid: &current_uid,
        },
        name,
    )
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
    args: &StatusArgs,
    home: &Path,
    store: &dyn CredentialStore,
) -> ExitCode {
    let Some(saved) = load(home) else {
        return failed(
            err,
            "this machine is not registered as a runtime: run `fogon runtime register`",
        );
    };
    let found = runtime_token(
        store,
        args.token_file.as_deref(),
        &saved.name,
        &saved.orchestrator,
    );
    let stored = found.is_ok();
    say(out, &format!("runtime: {}", saved.name));
    say(out, &format!("orchestrator: {}", saved.orchestrator));
    say(out, &format!("launcher: {}", saved.launcher));
    say(out, &format!("capacity: {}", saved.capacity));
    say(
        out,
        &format!(
            "token: {}",
            match &found {
                Ok((_, source)) => source.describe(),
                Err(_) => "not found (keychain, systemd credential, --token-file)",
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

/// Writes the token, alone, on standard output.
fn show_once(token: &str) -> std::io::Result<()> {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{token}")?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use fogon_core::factory::application::{CredentialError, CredentialKey};

    #[derive(Parser)]
    struct Wrap {
        #[command(flatten)]
        args: RegisterArgs,
    }

    #[test]
    fn a_launcher_that_cannot_enforce_egress_registers_as_reduced_isolation() {
        assert_eq!(Launcher::Sbx.reported(), ["sbx"]);
        assert_eq!(Launcher::Docker.reported(), ["docker", "reduced-isolation"]);
        assert_eq!(Launcher::Host.reported(), ["host", "reduced-isolation"]);
    }

    struct Unused;
    impl CredentialStore for Unused {
        fn get(&self, _: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
            unreachable!("a --save-token destination never asks the keychain")
        }
        fn set(&self, _: &CredentialKey, _: &Secret) -> Result<(), CredentialError> {
            unreachable!()
        }
        fn delete(&self, _: &CredentialKey) -> Result<bool, CredentialError> {
            unreachable!()
        }
        fn name(&self) -> &'static str {
            "unused"
        }
    }

    fn args(save: &str) -> RegisterArgs {
        Wrap::parse_from([
            "x",
            "--orchestrator",
            "https://o.test",
            "--name",
            "n",
            "--token-stdin",
            "--save-token",
            save,
        ])
        .args
    }

    #[test]
    fn save_token_dash_is_refused_on_a_terminal_before_registering() {
        let key = runtime_key("n", "https://o.test");
        let on_terminal = check_destination(&args("-"), &Unused, &key, true).unwrap_err();
        assert!(on_terminal.contains("terminal") && on_terminal.contains("nothing was registered"));
        assert!(on_terminal.contains("systemd-creds encrypt --name=fogon-runtime-token"));
        assert!(check_destination(&args("-"), &Unused, &key, false).is_ok());
    }
}
