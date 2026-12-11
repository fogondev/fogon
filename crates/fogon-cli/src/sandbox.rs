//! `fogon sandbox`: the agents' Docker Sandboxes runtime (D82).
//!
//! `build` makes the template, `up` creates one sandbox per project agent and installs the agents' settings
//! inside, `serve` runs the memory bridge and the Multica daemon with this command's
//! `exec` as its `claude`. `relay` is the `fogon-mcp` the sandboxes run.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::Duration;

use fogon_launcher::bridge::{self, Bridge, Header};
use fogon_launcher::config::SandboxConfig;
use fogon_launcher::env_file;
use fogon_launcher::shim::{self, ExecPlan, GUEST_FOGON, Run};

use crate::say;

mod commit;

/// `fogon sandbox` and its options.
#[derive(Debug, clap::Args)]
pub(crate) struct SandboxArgs {
    /// The sandbox configuration (default `~/.fogon/sandbox.yaml`; every key is optional).
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
    #[command(subcommand)]
    command: SandboxCommand,
}

/// `fogon sandbox serve` as the user's launchd agent.
#[derive(Debug, clap::Subcommand)]
enum ServiceAction {
    /// Run `fogon sandbox serve` at login and whenever it stops (a launchd agent of this user).
    ///
    /// Run it from the `fogon` that should serve (for example `~/.fogon/bin/fogon`) and with the
    /// PATH that finds `sbx`, `multica` and `docker`: the agent keeps both.
    Install,
    /// Stop the agent and remove it.
    Uninstall,
}

mod service;

#[derive(Debug, clap::Subcommand)]
enum SandboxCommand {
    /// Build the template image from `sandbox/Dockerfile` and load it into Docker Sandboxes.
    ///
    /// Run it from the repository root (or pass `--context`). Existing sandboxes keep the template
    /// they were created from: recreate them with `fogon sandbox down --remove` and `up`.
    Build {
        /// The repository root, the build context.
        #[arg(long, default_value = ".")]
        context: PathBuf,
    },
    /// Create (or update) one sandbox per station and install the stations' settings inside.
    ///
    /// Without stations, every station of `factory.yaml`. Safe to run again: it only creates what is
    /// missing and reinstalls the settings. The sandboxes are left stopped: each starts with its
    /// station's first turn.
    Up {
        /// Only these stations (project names).
        stations: Vec<String>,
    },
    /// Show the template, the token file, the bridge and the sandboxes.
    Status,
    /// Stop the sandboxes (they keep their disks); `--remove` deletes them.
    Down {
        /// Delete the sandboxes and everything installed in them.
        #[arg(long)]
        remove: bool,
        /// Only these stations.
        stations: Vec<String>,
    },
    /// Run the memory bridge and the Multica daemon, in the foreground.
    Serve,
    /// Run only the memory bridge, in the foreground.
    Bridge,
    /// Keep `serve` running as a launchd agent: `install` or `uninstall`.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// The `claude` the Multica daemon starts: runs the turn inside the agent's sandbox.
    #[command(hide = true)]
    Exec {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// The `fogon-mcp` inside a sandbox: sends the command to the memory bridge.
    #[command(hide = true)]
    Relay {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// Where the host keeps the runtime's own files.
fn state_dir(home: &Path) -> PathBuf {
    home.join(".fogon").join("sandbox")
}

fn program(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

fn sbx() -> Command {
    Command::new(program("FOGON_SBX", "sbx"))
}

/// Runs one `fogon sandbox` command.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: SandboxArgs,
    factory_file: &Path,
    home: Option<&Path>,
) -> ExitCode {
    if let SandboxCommand::Relay { args } = &args.command {
        return relay(err, args, home);
    }
    let Some(home) = home else {
        say(err, "fogon sandbox: HOME is not set");
        return ExitCode::from(2);
    };
    let file = args
        .file
        .clone()
        .unwrap_or_else(|| home.join(".fogon").join("sandbox.yaml"));
    let config = match SandboxConfig::load(&file, home) {
        Ok(config) => config,
        Err(error) => {
            say(err, &format!("fogon sandbox: {error}"));
            return ExitCode::from(2);
        }
    };
    let result = match args.command {
        SandboxCommand::Exec { args } => return exec(out, err, &config, &args, home),
        SandboxCommand::Relay { .. } => unreachable!("handled above"),
        SandboxCommand::Build { context } => build(out, &config, &context, home),
        SandboxCommand::Up { stations } => up(out, &config, factory_file, stations, home),
        SandboxCommand::Status => status(out, &config, &file, home),
        SandboxCommand::Down { remove, stations } => {
            down(out, &config, factory_file, stations, remove)
        }
        SandboxCommand::Serve => serve(out, &config, home, true),
        SandboxCommand::Bridge => serve(out, &config, home, false),
        SandboxCommand::Service { action } => match action {
            ServiceAction::Install => service::install(out, args.file.as_deref(), home),
            ServiceAction::Uninstall => service::uninstall(out, home),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // Like a process the signal ended: 128 + SIGTERM.
        Err(error) if error == STOPPED => ExitCode::from(143),
        Err(error) => {
            say(err, &format!("fogon sandbox: {error}"));
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------------------------
// build

/// The version in `multica version`'s first line (`multica 0.11.1 (commit: ...)`).
fn multica_version(text: &str) -> Option<String> {
    let version = text.lines().next()?.strip_prefix("multica ")?;
    let version = version.split_whitespace().next()?;
    version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        .then(|| version.to_owned())
}

fn build(
    out: &mut dyn Write,
    config: &SandboxConfig,
    context: &Path,
    home: &Path,
) -> Result<(), String> {
    let dockerfile = context.join("sandbox").join("Dockerfile");
    if !dockerfile.is_file() {
        return Err(format!(
            "{} not found: run it from the repository root or pass --context",
            dockerfile.display()
        ));
    }
    let docker = program("FOGON_DOCKER", "docker");
    say(
        out,
        &format!(
            "building {} (this takes a while the first time)",
            config.template
        ),
    );
    let mut docker_build = Command::new(&docker);
    docker_build
        .args(["build", "-f"])
        .arg(&dockerfile)
        .args(["-t", &config.template]);
    // The stations' multica CLI matches the host's daemon; without one, the Dockerfile's default.
    let multica = Command::new(program("FOGON_MULTICA", "multica"))
        .arg("version")
        .output()
        .ok()
        .and_then(|o| multica_version(&String::from_utf8_lossy(&o.stdout)));
    if let Some(version) = &multica {
        say(out, &format!("multica CLI for the stations: {version}"));
        docker_build.args(["--build-arg", &format!("MULTICA_VERSION={version}")]);
    }
    status_of(docker_build.arg(context), "docker build")?;
    let version = output_of(
        Command::new(&docker).args([
            "run",
            "--rm",
            "--entrypoint",
            "claude",
            &config.template,
            "--version",
        ]),
        "claude --version in the template",
    )?;
    let dir = state_dir(home);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(dir.join("claude-version"), version.trim())
        .map_err(|e| format!("claude-version: {e}"))?;
    let tar = dir.join("template.tar");
    status_of(
        Command::new(&docker)
            .args(["save", "-o"])
            .arg(&tar)
            .arg(&config.template),
        "docker save",
    )?;
    let loaded = status_of(
        sbx().args(["template", "load"]).arg(&tar),
        "sbx template load",
    );
    let _ = std::fs::remove_file(&tar);
    loaded?;
    say(
        out,
        &format!("loaded {} ({})", config.template, version.trim()),
    );
    say(
        out,
        "existing sandboxes keep their old template: `fogon sandbox down --remove` and `fogon sandbox up` to recreate them",
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// up

fn factory_stations(
    factory_file: &Path,
) -> Result<(fogon_core::factory::domain::Factory, Vec<String>), String> {
    let env = crate::ProcessEnvironment;
    let factory = crate::config::try_load(factory_file, &crate::config::WithoutToken(&env))
        .map_err(|failure| match failure {
            crate::config::Failure::Source(text) => text,
            crate::config::Failure::Issues(lines) => lines.join("; "),
        })?;
    // The agent of each project has a sandbox of its own, named like the project (D105).
    let stations: BTreeSet<String> = project_stations(&factory).into_iter().collect();
    Ok((factory, stations.into_iter().collect()))
}

/// The stations of the projects that have an agent: the project's name.
fn project_stations(factory: &fogon_core::factory::domain::Factory) -> Vec<String> {
    factory
        .projects()
        .iter()
        .filter(|project| factory.profile_of(project).is_some())
        .map(|project| project.name.as_str().to_owned())
        .collect()
}

/// The project each station's memory is, decided by the host and kept in `bridge-projects.json`
/// (D105): the agent's own project, which is its station id. The bridge never takes it from the
/// sandbox.
fn bound_projects(stations: &[String]) -> BTreeMap<String, String> {
    stations
        .iter()
        .map(|station| (station.clone(), station.clone()))
        .collect()
}

fn chosen_stations(factory_file: &Path, stations: Vec<String>) -> Result<Vec<String>, String> {
    if stations.is_empty() {
        return factory_stations(factory_file).map(|(_, stations)| stations);
    }
    for station in &stations {
        if !fogon_launcher::config::is_station_name(station) {
            return Err(format!("{station:?} is not a project name"));
        }
    }
    Ok(stations)
}

fn up(
    out: &mut dyn Write,
    config: &SandboxConfig,
    factory_file: &Path,
    stations: Vec<String>,
    home: &Path,
) -> Result<(), String> {
    let (factory, all) = factory_stations(factory_file)?;
    let stations = if stations.is_empty() {
        all
    } else {
        chosen_stations(factory_file, stations)?
    };
    if !config.workspaces.is_dir() {
        std::fs::create_dir_all(&config.workspaces)
            .map_err(|e| format!("{}: {e}", config.workspaces.display()))?;
    }
    if !config.env_file.is_file() {
        say(
            out,
            &format!(
                "warning: {} is missing: the sandboxes have no Claude session. Create it with CLAUDE_CODE_OAUTH_TOKEN=<token from `claude setup-token`> (mode 0600)",
                config.env_file.display()
            ),
        );
    }
    let dir = state_dir(home);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tokens_file = dir.join("bridge.json");
    let mut tokens = read_tokens(&tokens_file);
    let seed = Seed::new(&factory, factory_file, home)?;
    for station in &stations {
        let name = config.sandbox_name(station);
        say(out, &format!("== {name}"));
        ensure_sandbox(out, config, station, &name)?;
        let token = tokens
            .entry(station.clone())
            .or_insert_with(new_token)
            .clone();
        seed.install(out, config, &name, &token)?;
        // Stopped until its first turn: `sbx exec` starts it again in about a second.
        let _ = sbx()
            .args(["stop", &name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    write_private(
        &tokens_file,
        &serde_json::to_string_pretty(&tokens).map_err(|e| e.to_string())?,
    )?;
    // The project of each station, bound here by the host (D105), added to what earlier runs bound.
    let projects_file = dir.join("bridge-projects.json");
    let mut projects = read_tokens(&projects_file);
    projects.extend(bound_projects(&stations));
    write_private(
        &projects_file,
        &serde_json::to_string_pretty(&projects).map_err(|e| e.to_string())?,
    )?;
    let wrapper = write_wrapper(&dir)?;
    say(
        out,
        &format!("claude for the Multica daemon: {}", wrapper.display()),
    );
    say(
        out,
        "next: `fogon sandbox serve` (bridge + daemon), `fogon sandbox status` to check",
    );
    Ok(())
}

fn ensure_sandbox(
    out: &mut dyn Write,
    config: &SandboxConfig,
    station: &str,
    name: &str,
) -> Result<(), String> {
    let settings = config.station(station);
    let exists = sbx()
        .args(["inspect", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if exists {
        say(out, "exists");
    } else {
        let mut create = sbx();
        create.args([
            "create",
            "--name",
            name,
            "--pull",
            "never",
            "-t",
            &config.template,
            "--no-progress",
        ]);
        if let Some(memory) = &settings.memory {
            create.args(["-m", memory]);
        }
        if let Some(cpus) = settings.cpus {
            create.args(["--cpus", &cpus.to_string()]);
        }
        create
            .arg("claude")
            .arg(&config.workspaces)
            .args(&settings.mounts);
        status_of(&mut create, "sbx create")?;
    }
    let port = config.bridge_port;
    let mut rules = vec![
        format!("localhost:{port}"),
        format!("host.docker.internal:{port}"),
    ];
    rules.extend(settings.network.iter().cloned());
    for rule in rules {
        // An allow rule that is already there is refused: that is fine.
        let _ = sbx()
            .args(["policy", "allow", "network", "--sandbox", name, &rule])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    github_secret(out, config, name)?;
    for port in &settings.ports {
        let _ = sbx()
            .args(["port", "publish", name, port])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

/// Hands the agents' GitHub token to the sandbox's credential proxy, through stdin.
fn github_secret(out: &mut dyn Write, config: &SandboxConfig, name: &str) -> Result<(), String> {
    let Ok(token) = std::fs::read(&config.github_token_file) else {
        say(
            out,
            &format!(
                "warning: {} is missing: this sandbox cannot push or use gh",
                config.github_token_file.display()
            ),
        );
        return Ok(());
    };
    // `--force` replaces the token `up` set before; the prompt and its echo stay out of the output.
    let mut child = sbx()
        .args([
            "--no-input",
            "secret",
            "set",
            "github",
            "--force",
            "--sandbox",
            name,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("sbx: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(String::from_utf8_lossy(&token).trim().as_bytes())
            .map_err(|e| format!("sbx secret set: {e}"))?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        say(out, "github token handed to the credential proxy");
        Ok(())
    } else {
        // sbx masks the secret in its messages; the first line says why.
        let why = String::from_utf8_lossy(&output.stderr);
        let why = why
            .lines()
            .find(|line| line.contains("error"))
            .unwrap_or("")
            .trim();
        Err(format!(
            "sbx secret set github --sandbox {name} failed: {why}"
        ))
    }
}

/// The factory file the sandboxes get: the host's, with the projects of the folders opened on
/// this machine (D94) written into `projects`, since the folders are not in the sandbox. Without
/// them the install inside writes no `mcp.json` and the agent's runs fail. A file with no folder
/// list beside it is sent as it is.
fn seed_factory_text(factory_file: &Path) -> Result<Vec<u8>, String> {
    use fogon_core::factory::application::{FactorySource, FolderProject, ProjectFolders};

    let text =
        std::fs::read(factory_file).map_err(|e| format!("{}: {e}", factory_file.display()))?;
    let Some(folders) = fogon_yaml::DiskFolders::beside(factory_file, 0) else {
        return Ok(text);
    };
    let opened = folders
        .opened()
        .map_err(|e| format!("{}: {e}", folders.path().display()))?;
    if opened.is_empty() {
        return Ok(text);
    }
    let mut draft = fogon_yaml::YamlFactoryFile::new(factory_file)
        .load()
        .map_err(|e| format!("{}: {e}", factory_file.display()))?;
    for folder in opened {
        // The host already loaded the same list (`factory_stations`), so an invalid project file
        // has stopped `up` before this; a folder that is gone is skipped as it is there.
        if let FolderProject::Found(project) = folders.read_project(&folder)
            && !draft
                .projects
                .iter()
                .any(|known| known.name == project.name)
        {
            draft.projects.push(project);
        }
    }
    Ok(fogon_yaml::render_factory(&draft).into_bytes())
}

/// What every sandbox gets: the factory file, a copy of the sync state and the variables the
/// factory names.
struct Seed {
    factory_text: Vec<u8>,
    state: Vec<u8>,
    env: Vec<(String, String)>,
}

impl Seed {
    fn new(
        factory: &fogon_core::factory::domain::Factory,
        factory_file: &Path,
        home: &Path,
    ) -> Result<Self, String> {
        let factory_text = seed_factory_text(factory_file)?;
        let state_path = fogon_sqlite::resolve_state_path(
            None,
            std::env::var_os("FOGON_STATE_PATH"),
            Some(home.to_path_buf()),
        )
        .map_err(|e| e.to_string())?;
        let copy = state_dir(home).join("state-copy.db");
        let _ = std::fs::remove_file(&copy);
        // A consistent single-file copy, WAL included, without writing to the live database.
        status_of(
            Command::new(program("FOGON_SQLITE3", "sqlite3"))
                .arg("-readonly")
                .arg(&state_path)
                .arg(format!(".backup '{}'", copy.display())),
            "sqlite3 .backup of the sync state",
        )?;
        let state = std::fs::read(&copy).map_err(|e| format!("{}: {e}", copy.display()))?;
        let _ = std::fs::remove_file(&copy);
        let text = String::from_utf8_lossy(&factory_text);
        let mut env = vec![
            (
                "MULTICA_URL".to_owned(),
                factory.orchestrator().url().to_owned(),
            ),
            (
                "MULTICA_WORKSPACE".to_owned(),
                factory.orchestrator().workspace().to_owned(),
            ),
        ];
        for name in referenced_vars(&text) {
            let value = if name.to_ascii_uppercase().contains("TOKEN") {
                "not-used".to_owned()
            } else {
                std::env::var(&name).unwrap_or_default()
            };
            env.retain(|(known, _)| known != &name);
            env.push((name, value));
        }
        Ok(Self {
            factory_text,
            state,
            env,
        })
    }

    fn install(
        &self,
        out: &mut dyn Write,
        config: &SandboxConfig,
        name: &str,
        token: &str,
    ) -> Result<(), String> {
        put(name, ".fogon/seed/factory.yaml", &self.factory_text)?;
        put(name, ".fogon/seed/state.db", &self.state)?;
        let bridge = serde_json::json!({
            "address": format!("host.docker.internal:{}", config.bridge_port),
            "token": token,
        });
        put(name, ".fogon/bridge.json", bridge.to_string().as_bytes())?;
        let mut install = sbx();
        install.args([
            "exec",
            "-e",
            &format!("FOGON_STATE_PATH={GUEST_FOGON}/seed/state.db"),
        ]);
        for (key, value) in &self.env {
            install.args(["-e", &format!("{key}={value}")]);
        }
        install.args([
            name,
            "sh",
            "-c",
            &format!(
                "cd {GUEST_FOGON} && mkdir -p brasa && fogon permissions install --no-os-sandbox --open-commands --config seed/factory.yaml --stack-commands '{}'",
                config.stack_commands.replace('\'', "")
            ),
        ]);
        let text = output_of(&mut install, "fogon permissions install in the sandbox")?;
        if let Some(line) = text.lines().last() {
            say(out, line);
        }
        for (key, value) in [
            ("user.name", &config.git_name),
            ("user.email", &config.git_email),
        ] {
            if let Some(value) = value {
                status_of(
                    sbx().args(["exec", name, "git", "config", "--global", key, value]),
                    "git config",
                )?;
            }
        }
        Ok(())
    }
}

/// `${NAME}` references in the factory file.
fn referenced_vars(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        rest = &rest[start + 2..];
        if let Some(end) = rest.find('}') {
            let name = &rest[..end];
            if !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !names.iter().any(|known| known == name)
            {
                names.push(name.to_owned());
            }
            rest = &rest[end..];
        }
    }
    names
}

/// Writes `bytes` to `path` (relative to the agent's home) inside the sandbox, mode 0600.
fn put(sandbox: &str, path: &str, bytes: &[u8]) -> Result<(), String> {
    let script =
        format!("umask 077; mkdir -p \"$(dirname \"$HOME/{path}\")\" && cat > \"$HOME/{path}\"");
    let mut child = sbx()
        .args(["exec", "-i", sandbox, "sh", "-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("sbx: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(bytes)
            .map_err(|e| format!("writing {path}: {e}"))?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("could not write {path} in {sandbox}"))
    }
}

fn read_tokens(path: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn new_token() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 24];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    assert!(read.is_ok(), "no /dev/urandom: cannot make a bridge token");
    bytes
        .iter()
        .fold(String::with_capacity(48), |mut hex, byte| {
            let _ = std::fmt::Write::write_fmt(&mut hex, format_args!("{byte:02x}"));
            hex
        })
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// `~/.fogon/sandbox/bin/claude`: what `MULTICA_CLAUDE_PATH` points at.
fn write_wrapper(dir: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let exe = std::env::current_exe().map_err(|e| format!("this executable: {e}"))?;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let path = bin.join("claude");
    let text = format!(
        "#!/bin/sh\n# Written by `fogon sandbox up`: runs each agent turn inside the agent's sandbox.\nexec '{}' sandbox exec \"$@\"\n",
        exe.display().to_string().replace('\'', "'\\''")
    );
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

// ---------------------------------------------------------------------------------------------
// status, down

fn status(
    out: &mut dyn Write,
    config: &SandboxConfig,
    file: &Path,
    home: &Path,
) -> Result<(), String> {
    let mark = |ok: bool| if ok { "ok  " } else { "MISSING" };
    say(
        out,
        &format!(
            "config     {} ({})",
            file.display(),
            if file.is_file() { "file" } else { "defaults" }
        ),
    );
    let templates =
        output_of(sbx().args(["template", "ls"]), "sbx template ls").unwrap_or_default();
    let (repo, tag) = config
        .template
        .split_once(':')
        .unwrap_or((&config.template, "latest"));
    let has_template = templates
        .lines()
        .any(|line| line.contains(repo) && line.split_whitespace().nth(1) == Some(tag));
    say(
        out,
        &format!("{} template {}", mark(has_template), config.template),
    );
    say(
        out,
        &format!(
            "{} token    {}",
            mark(config.env_file.is_file()),
            config.env_file.display()
        ),
    );
    let version =
        std::fs::read_to_string(state_dir(home).join("claude-version")).unwrap_or_default();
    say(
        out,
        &format!("{} claude   {}", mark(!version.is_empty()), version.trim()),
    );
    let bridge = TcpStream::connect_timeout(
        &([127, 0, 0, 1], config.bridge_port).into(),
        Duration::from_millis(300),
    )
    .is_ok();
    say(
        out,
        &format!("{} bridge   127.0.0.1:{}", mark(bridge), config.bridge_port),
    );
    let service = if service::installed(home) {
        format!("ok   service  {} (launchd)", service::LABEL)
    } else {
        "--   service  not installed: `fogon sandbox service install` keeps serve running"
            .to_owned()
    };
    say(out, &service);
    say(
        out,
        &format!("     workspaces {}", config.workspaces.display()),
    );
    let list = output_of(sbx().arg("ls"), "sbx ls")?;
    for (index, line) in list.lines().enumerate() {
        if index == 0 || line.trim_start().starts_with(&config.prefix) {
            say(out, line);
        }
    }
    Ok(())
}

fn down(
    out: &mut dyn Write,
    config: &SandboxConfig,
    factory_file: &Path,
    stations: Vec<String>,
    remove: bool,
) -> Result<(), String> {
    let stations = if stations.is_empty() {
        let names = output_of(sbx().args(["ls", "-q"]), "sbx ls")?;
        names
            .lines()
            .filter_map(|name| name.trim().strip_prefix(&config.prefix).map(str::to_owned))
            .collect()
    } else {
        chosen_stations(factory_file, stations)?
    };
    for station in stations {
        let name = config.sandbox_name(&station);
        let verb = if remove {
            ["rm", "-f"].as_slice()
        } else {
            ["stop"].as_slice()
        };
        let ok = sbx()
            .args(verb)
            .arg(&name)
            .status()
            .is_ok_and(|s| s.success());
        say(
            out,
            &format!(
                "{} {name}",
                if ok {
                    if remove { "removed" } else { "stopped" }
                } else {
                    "failed"
                }
            ),
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// serve, bridge

fn serve(
    out: &mut dyn Write,
    config: &SandboxConfig,
    home: &Path,
    with_daemon: bool,
) -> Result<(), String> {
    let db = start_bridge(config, home)?;
    say(
        out,
        &format!(
            "memory bridge on port {} → {}",
            config.bridge_port,
            db.display()
        ),
    );
    if !with_daemon {
        loop {
            std::thread::park();
        }
    }
    let wrapper = state_dir(home).join("bin").join("claude");
    if !wrapper.is_file() {
        return Err("no claude wrapper: run `fogon sandbox up` first".to_owned());
    }
    let multica = program("FOGON_MULTICA", "multica");
    say(
        out,
        &format!(
            "Multica daemon: profile {}, runs in {}",
            config.multica_profile,
            config.workspaces.display()
        ),
    );
    let _ = out.flush();
    let mut daemon = Command::new(&multica);
    daemon
        .args([
            "--profile",
            &config.multica_profile,
            "daemon",
            "start",
            "--foreground",
        ])
        .arg("--workspaces-root")
        .arg(&config.workspaces)
        .env("MULTICA_CLAUDE_PATH", &wrapper)
        // Only the sandboxed claude: no other agent CLI on the daemon's PATH.
        .env("PATH", daemon_path(&multica));
    if let Some(id) = &config.daemon_id {
        daemon.env("MULTICA_DAEMON_ID", id);
    }
    // Run directories are never reused: their Rust target/ and node_modules/ are dead weight
    // once the run ends, so the daemon's GC removes them after an hour (unless already set).
    for (key, value) in [
        (
            "MULTICA_GC_ARTIFACT_PATTERNS",
            "node_modules,.next,.turbo,target",
        ),
        ("MULTICA_GC_ARTIFACT_TTL", "1h"),
        ("MULTICA_GC_INTERVAL", "30m"),
    ] {
        if std::env::var_os(key).is_none() {
            daemon.env(key, value);
        }
    }
    let child = daemon.spawn().map_err(|e| format!("{multica}: {e}"))?;
    match run_daemon(child)? {
        Daemon::Stopped => Err(STOPPED.to_owned()),
        Daemon::Ended(status) if status.success() => Ok(()),
        Daemon::Ended(status) => Err(format!("the Multica daemon ended: {status}")),
    }
}

/// What `serve` reports when SIGTERM or SIGINT stopped it (launchd stops its agents this way).
const STOPPED: &str = "stopped";

enum Daemon {
    Ended(std::process::ExitStatus),
    Stopped,
}

/// Waits for the Multica daemon. On SIGTERM or SIGINT it passes SIGTERM on and waits for the
/// daemon to end (killing it after 30 s), so no daemon outlives its bridge.
fn run_daemon(mut child: std::process::Child) -> Result<Daemon, String> {
    use tokio::signal::unix::{SignalKind, signal};
    let pid = child.id().to_string();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async move {
        let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
        let mut int = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        let (kill_tx, kill_rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => {}
                    Err(e) => break Err(e.to_string()),
                }
                if kill_rx.try_recv().is_ok() {
                    let _ = child.kill();
                }
                std::thread::sleep(Duration::from_millis(200));
            };
            let _ = done_tx.send(status);
        });
        tokio::pin!(done_rx);
        tokio::select! {
            status = &mut done_rx => {
                Ok(Daemon::Ended(status.map_err(|e| e.to_string())??))
            }
            _ = term.recv() => stop_daemon(&pid, done_rx, kill_tx).await,
            _ = int.recv() => stop_daemon(&pid, done_rx, kill_tx).await,
        }
    })
}

async fn stop_daemon(
    pid: &str,
    done: std::pin::Pin<
        &mut tokio::sync::oneshot::Receiver<Result<std::process::ExitStatus, String>>,
    >,
    kill: std::sync::mpsc::Sender<()>,
) -> Result<Daemon, String> {
    let _ = Command::new("kill").args(["-TERM", pid]).status();
    let mut done = done;
    if tokio::time::timeout(Duration::from_secs(30), &mut done)
        .await
        .is_err()
    {
        let _ = kill.send(());
        let _ = done.await;
    }
    Ok(Daemon::Stopped)
}

/// Starts the bridge's listeners (IPv4 and IPv6 loopback) in the background; returns Brasa's
/// database it serves.
fn start_bridge(config: &SandboxConfig, home: &Path) -> Result<PathBuf, String> {
    let tokens: BTreeMap<String, String> = read_tokens(&state_dir(home).join("bridge.json"))
        .into_iter()
        .map(|(station, token)| (token, station))
        .collect();
    if tokens.is_empty() {
        return Err("no bridge tokens: run `fogon sandbox up` first".to_owned());
    }
    let mcp = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("fogon-mcp")))
        .filter(|path| path.is_file())
        .ok_or("fogon-mcp is not next to this fogon")?;
    let db = std::env::var_os("FOGON_MEMORY_PATH")
        .filter(|path| !path.is_empty())
        .map_or_else(
            || home.join(".fogon").join("brasa").join("memory.db"),
            PathBuf::from,
        );
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let base_env = ["HOME", "PATH", "LANG", "TMPDIR"]
        .iter()
        .filter_map(|key| {
            std::env::var(key)
                .ok()
                .map(|value| ((*key).to_owned(), value))
        })
        .collect();
    let served = Arc::new(Bridge {
        mcp,
        db: db.clone(),
        state_db: fogon_sqlite::resolve_state_path(
            None,
            std::env::var_os("FOGON_STATE_PATH"),
            Some(home.to_path_buf()),
        )
        .ok(),
        tokens,
        projects: read_tokens(&state_dir(home).join("bridge-projects.json")),
        // A project agent's policy never lets it read outside text (D67), so no station here.
        network: BTreeSet::new(),
        base_env,
    });
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|line: &str| {
        let _ = writeln!(std::io::stderr(), "fogon sandbox bridge: {line}");
    });
    let mut bound = 0;
    for address in [
        format!("127.0.0.1:{}", config.bridge_port),
        format!("[::1]:{}", config.bridge_port),
    ] {
        match TcpListener::bind(&address) {
            Ok(listener) => {
                bound += 1;
                let served = Arc::clone(&served);
                let log = Arc::clone(&log);
                std::thread::spawn(move || bridge::serve(&listener, &served, &log));
            }
            Err(error) if bound == 0 => return Err(format!("bridge on {address}: {error}")),
            Err(_) => {}
        }
    }
    Ok(db)
}

fn daemon_path(multica: &str) -> String {
    let mut path = "/usr/bin:/bin:/usr/sbin:/sbin".to_owned();
    let located = Path::new(multica)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("PATH").and_then(|paths| {
                std::env::split_paths(&paths).find(|dir| dir.join(multica).is_file())
            })
        });
    if let Some(dir) = located {
        path = format!("{}:{path}", dir.display());
    }
    path
}

// ---------------------------------------------------------------------------------------------
// exec, relay

fn exec(
    out: &mut dyn Write,
    err: &mut dyn Write,
    config: &SandboxConfig,
    args: &[String],
    home: &Path,
) -> ExitCode {
    if args == ["--version"] {
        let version =
            std::fs::read_to_string(state_dir(home).join("claude-version")).unwrap_or_default();
        if version.trim().is_empty() {
            say(
                err,
                "fogon sandbox exec: no template yet: run `fogon sandbox build`",
            );
            return ExitCode::FAILURE;
        }
        say(out, version.trim());
        return ExitCode::SUCCESS;
    }
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    let read = |path: &Path| std::fs::read_to_string(path).ok();
    let env_dir = env_file::dir_of(home);
    let sandbox_env = config
        .env_file
        .is_file()
        .then(|| std::fs::read_to_string(&config.env_file).ok())
        .flatten();
    let plan = match shim::plan(
        config,
        &Run {
            env: &env,
            args,
            cwd: &cwd,
            pid: std::process::id(),
            read_settings: &read,
            env_dir: &env_dir,
            sandbox_env: sandbox_env.as_deref(),
        },
    ) {
        Ok(plan) => plan,
        Err(error) => {
            say(err, &format!("fogon sandbox exec: {error}"));
            return ExitCode::FAILURE;
        }
    };
    match run_turn(&plan, &env_dir, home) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            say(err, &format!("fogon sandbox exec: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// Runs the turn; on SIGTERM or SIGINT (a cancel) ends the process group inside the sandbox,
/// because ending `sbx exec` does not. The run's env file is written after the signal handlers
/// are in place and removed when the turn ends, whatever way it ends.
fn run_turn(plan: &ExecPlan, env_dir: &Path, home: &Path) -> Result<u8, String> {
    use tokio::signal::unix::{SignalKind, signal};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let kill = shim::kill_args(plan, 10);
    runtime.block_on(async move {
        let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
        let mut int = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;
        env_file::prepare_dir(env_dir, home)?;
        env_file::sweep(env_dir, env_file::STALE_AFTER);
        let _file = env_file::write(&plan.env_file, &plan.env.render())?;
        let mut child = sbx()
            .args(&plan.sbx_args)
            .spawn()
            .map_err(|e| format!("sbx: {e}"))?;
        let wait = tokio::task::spawn_blocking(move || child.wait());
        tokio::pin!(wait);
        let code = |status: std::process::ExitStatus| {
            u8::try_from(status.code().unwrap_or(1)).unwrap_or(1)
        };
        tokio::select! {
            status = &mut wait => {
                let status = status.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
                Ok(code(status))
            }
            _ = term.recv() => cancel(kill, wait).await,
            _ = int.recv() => cancel(kill, wait).await,
        }
    })
}

async fn cancel(
    kill: Vec<String>,
    wait: std::pin::Pin<&mut tokio::task::JoinHandle<std::io::Result<std::process::ExitStatus>>>,
) -> Result<u8, String> {
    let _ = tokio::task::spawn_blocking(move || {
        sbx()
            .args(&kill)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
    })
    .await;
    let _ = tokio::time::timeout(Duration::from_secs(15), wait).await;
    Ok(143)
}

fn relay(err: &mut dyn Write, args: &[String], home: Option<&Path>) -> ExitCode {
    // A hook must never block the station's turn: `pack` and `reflected` exit 0 on failure.
    let hook = matches!(args.first().map(String::as_str), Some("pack" | "reflected"));
    let fail = |err: &mut dyn Write, message: &str| {
        say(err, &format!("fogon-mcp (sandbox relay): {message}"));
        if hook {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    };
    let Some(home) = home else {
        return fail(err, "HOME is not set");
    };
    let path = home.join(".fogon").join("bridge.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return fail(
            err,
            &format!(
                "{} is missing: run `fogon sandbox up` on the host",
                path.display()
            ),
        );
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return fail(err, &format!("{} is not valid", path.display()));
    };
    let (Some(address), Some(token)) = (value["address"].as_str(), value["token"].as_str()) else {
        return fail(err, &format!("{} has no address or token", path.display()));
    };
    let header = Header {
        token: token.to_owned(),
        args: args.to_vec(),
        env: std::env::vars()
            .filter(|(name, _)| name.starts_with("MULTICA_"))
            .collect(),
    };
    match bridge::relay(address, &header, std::io::stdin(), &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(err, &format!("memory bridge at {address}: {error}")),
    }
}

fn status_of(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("{what}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what} failed ({status})"))
    }
}

fn output_of(command: &mut Command, what: &str) -> Result<String, String> {
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{what}: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!("{what} failed ({})", output.status))
    }
}

#[cfg(test)]
mod tests {
    use super::{multica_version, referenced_vars, seed_factory_text};

    /// The sandbox has no opened folders, so the seed carries their projects in `projects`
    /// (without them the install writes no `mcp.json` and the agent's run fails).
    #[test]
    fn the_seed_carries_the_projects_of_the_opened_folders() {
        let home = tempfile::tempdir().unwrap();
        let fogon = home.path().join(".fogon");
        let folder = home.path().join("shop");
        std::fs::create_dir_all(folder.join(".fogon")).unwrap();
        std::fs::create_dir_all(&fogon).unwrap();
        let factory = fogon.join("factory.yaml");
        std::fs::write(
            &factory,
            "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  workspace: acme\nproviders: [claude-code]\nruntimes:\n  - name: local\n    type: host\nagent_profiles:\n  - name: default\n    provider: claude-code\n    runtime: local\nprojects: []\nhuman:\n  language: en\n",
        )
        .unwrap();
        std::fs::write(
            fogon.join("folders.yaml"),
            format!(
                "schema: 1\nfolders:\n  - path: {:?}\n    name: shop\n",
                folder.display().to_string()
            ),
        )
        .unwrap();
        std::fs::write(
            folder.join(".fogon/project.yaml"),
            "schema: 1\nname: shop\nrepos:\n  - url: https://github.com/acme/shop\n    home: true\ndone_criteria: [CI is green]\n",
        )
        .unwrap();

        let text = String::from_utf8(seed_factory_text(&factory).unwrap()).unwrap();
        let draft = fogon_yaml::parse_factory("seed", &text).unwrap();
        let names: Vec<&str> = draft.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["shop"], "{text}");
        assert_eq!(draft.projects[0].done_criteria, ["CI is green"]);
        assert!(text.contains("${MULTICA_URL}"), "{text}");
    }

    /// A factory file outside `~/.fogon` has no opened folders: the seed is the file itself.
    #[test]
    fn a_factory_with_no_folder_list_is_seeded_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let factory = dir.path().join("factory.yaml");
        std::fs::write(&factory, "# kept as written\nprojects: []\n").unwrap();
        assert_eq!(
            seed_factory_text(&factory).unwrap(),
            b"# kept as written\nprojects: []\n"
        );
    }

    #[test]
    fn the_multica_version_comes_from_its_first_line() {
        assert_eq!(
            multica_version("multica 0.11.1 (commit: e1fe10d66, built: x)\ngo: go1.27.4\n"),
            Some("0.11.1".to_owned())
        );
        assert_eq!(multica_version("multica 0.11.1;rm -rf /\n"), None);
        assert_eq!(multica_version("something else\n"), None);
    }

    #[test]
    fn finds_the_factory_variables_once() {
        assert_eq!(
            referenced_vars(
                "url: ${MULTICA_URL}\ntoken: ${MULTICA_TOKEN}\nw: ${MULTICA_URL} ${bad-name} ${}"
            ),
            vec!["MULTICA_URL".to_owned(), "MULTICA_TOKEN".to_owned()]
        );
    }
}
