//! `fogon sandbox`: the project agents' Docker Sandboxes (D82), one microVM per project.
//!
//! `build` makes the template, `up` creates one sandbox per project and opens the runtime's tool
//! gateway to it (D132), `status` and `down` look at them and stop them. The agents themselves are
//! started by the runtime of `fogond` (launcher `sbx`), not from here.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use fogon_launcher::config::{DEFAULT_GATEWAY_PORT, SandboxConfig};
use fogon_launcher::gateway_rules;

use crate::say;

/// `fogon sandbox` and its options.
#[derive(Debug, clap::Args)]
pub(crate) struct SandboxArgs {
    /// The sandbox configuration (default `~/.fogon/sandbox.yaml`; every key is optional).
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
    #[command(subcommand)]
    command: SandboxCommand,
}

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
    /// Create (or update) one sandbox per project: `<prefix><project>`, with `~/.local/share/fogon/work`
    /// mounted, the network rule that lets its agent reach the runtime's gateway (`localhost` and
    /// `host.docker.internal` on port 47830, for that sandbox only) and the GitHub token.
    ///
    /// Without names, every project of `factory.yaml`. Safe to run again: it only creates what
    /// is missing and puts the rules back.
    Up {
        /// Only these projects.
        projects: Vec<String>,
    },
    /// Show the template, the token file and the sandboxes.
    Status,
    /// Stop the sandboxes (they keep their disks); `--remove` deletes them.
    Down {
        /// Delete the sandboxes and everything installed in them.
        #[arg(long)]
        remove: bool,
        /// Only these projects.
        projects: Vec<String>,
    },
}

/// Where the host keeps the sandbox files of this tool.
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
        SandboxCommand::Build { context } => build(out, &config, &context, home),
        SandboxCommand::Up { projects } => up(out, &config, factory_file, projects),
        SandboxCommand::Status => status(out, &config, &file, home),
        SandboxCommand::Down { remove, projects } => {
            down(out, &config, factory_file, projects, remove)
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(err, &format!("fogon sandbox: {error}"));
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------------------------
// build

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

/// The names of the projects of `factory.yaml` that have an agent profile.
fn factory_projects(factory_file: &Path) -> Result<Vec<String>, String> {
    let env = crate::ProcessEnvironment;
    let factory = crate::config::try_load(factory_file, &env).map_err(|failure| match failure {
        crate::config::Failure::Source(text) => text,
        crate::config::Failure::Issues(lines) => lines.join("; "),
    })?;
    let mut names: Vec<String> = factory
        .projects()
        .iter()
        .filter(|project| factory.profile_of(project).is_some())
        .map(|project| project.name.as_str().to_owned())
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn chosen_projects(factory_file: &Path, projects: Vec<String>) -> Result<Vec<String>, String> {
    if projects.is_empty() {
        return factory_projects(factory_file);
    }
    for project in &projects {
        if !fogon_launcher::config::is_station_name(project) {
            return Err(format!("{project:?} is not a project name"));
        }
    }
    Ok(projects)
}

fn up(
    out: &mut dyn Write,
    config: &SandboxConfig,
    factory_file: &Path,
    projects: Vec<String>,
) -> Result<(), String> {
    let projects = chosen_projects(factory_file, projects)?;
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
    for project in &projects {
        let name = config.sandbox_name(project);
        say(out, &format!("== {name}"));
        ensure_sandbox(out, config, project, &name)?;
    }
    say(
        out,
        "next: `fogon doctor` to check, `fogon sync` to apply the projects",
    );
    Ok(())
}

fn ensure_sandbox(
    out: &mut dyn Write,
    config: &SandboxConfig,
    project: &str,
    name: &str,
) -> Result<(), String> {
    let settings = config.station(project);
    let exists = sbx()
        .args(["inspect", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if exists {
        // A sandbox made before the per-project mounts still holds the whole root: refuse to use it.
        let listing = output_of(sbx().args(["ls", "--json"]), "sbx ls --json").unwrap_or_default();
        if let Some(found) = fogon_launcher::sandbox_facts::workspace_mismatch(
            &listing,
            name,
            &config.workspaces.join(project),
        ) {
            return Err(fogon_launcher::sandbox_facts::MountMismatch {
                project: project.to_owned(),
                sandbox: name.to_owned(),
                found,
                expected: config.workspaces.join(project).display().to_string(),
            }
            .message());
        }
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
        // Only this project's workspaces folder (`<root>/<project>`): the agent of one project
        // cannot reach another's checkouts. The run directories under it keep their host paths.
        let own = config.workspaces.join(project);
        std::fs::create_dir_all(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        create.arg("claude").arg(&own).args(&settings.mounts);
        status_of(&mut create, "sbx create")?;
    }
    // The gateway of the runtime (D132), for this sandbox only, then the configured extras.
    let mut rules = gateway_rules(DEFAULT_GATEWAY_PORT);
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
    projects: Vec<String>,
    remove: bool,
) -> Result<(), String> {
    let projects = if projects.is_empty() {
        let names = output_of(sbx().args(["ls", "-q"]), "sbx ls")?;
        names
            .lines()
            .filter_map(|name| name.trim().strip_prefix(&config.prefix).map(str::to_owned))
            .collect()
    } else {
        chosen_projects(factory_file, projects)?
    };
    for station in projects {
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
