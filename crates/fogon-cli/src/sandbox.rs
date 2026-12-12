//! `fogon sandbox`: the agents' Docker Sandboxes (D82).
//!
//! Since D149 the runtime of `fogond` (launcher `sbx`) makes one microVM per (workspace, agent,
//! project) on the first run of that pair, with its network rules, mounts and token. `build`
//! makes the template; `up` only says so; `status` and `down` look at the sandboxes and stop or
//! remove them.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use fogon_launcher::config::SandboxConfig;
use fogon_launcher::sandbox_facts::{is_pair_name, parse_listing, sbx_listing, template_present};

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
    /// Kept so scripts do not break: it creates nothing.
    ///
    /// Since D149 the runtime makes the sandbox of each (workspace, agent, project) pair on its
    /// first run, so there is nothing to set up ahead of time.
    Up {
        /// Ignored.
        projects: Vec<String>,
    },
    /// Show the template, the token file and the sandboxes (`<prefix>*`; the old per-project ones
    /// are marked as unused).
    Status,
    /// Stop the sandboxes (they keep their disks); `--remove` deletes them.
    ///
    /// Without names, every sandbox with the prefix. A name is a full sandbox name, or a project
    /// name for its old per-project sandbox; `--project` picks every sandbox that mounts that
    /// project's folder.
    Down {
        /// Delete the sandboxes and everything installed in them.
        #[arg(long)]
        remove: bool,
        /// Every sandbox that mounts the folder of this project (repeatable).
        #[arg(long = "project", value_name = "PROJECT")]
        project: Vec<String>,
        /// Sandbox names (see `fogon sandbox status`).
        names: Vec<String>,
    },
}

/// Where the host keeps the sandbox files of this tool.
fn state_dir(home: &Path) -> PathBuf {
    home.join(".fogon").join("sandbox")
}

fn sbx() -> Command {
    Command::new(fogon_launcher::sbx_program())
}

/// Runs one `fogon sandbox` command.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: SandboxArgs,
    _factory_file: &Path,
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
        SandboxCommand::Up { .. } => {
            up(out);
            Ok(())
        }
        SandboxCommand::Status => status(out, &config, &file, home),
        SandboxCommand::Down {
            remove,
            project,
            names,
        } => down(out, &config, &names, &project, remove),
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
    let docker = fogon_launcher::docker_program();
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
        "existing sandboxes keep their old template: `fogon sandbox down --remove` them, the runtime makes them again on the next run",
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// up

fn up(out: &mut dyn Write) {
    say(
        out,
        "nothing to do: the runtime makes the sandbox of each workspace, agent and project on demand, on its first run (D149)",
    );
    say(
        out,
        "`fogon sandbox build` loads the template; `fogon doctor` checks the sandboxes",
    );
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
    say(
        out,
        &format!(
            "{} template {}",
            mark(template_present(&templates, &config.template)),
            config.template
        ),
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
        let name = line.split_whitespace().next().unwrap_or("");
        if index == 0 {
            say(out, line);
        } else if name.starts_with(&config.prefix) {
            if is_pair_name(&config.prefix, name) {
                say(out, line);
            } else {
                let project = name.strip_prefix(&config.prefix).unwrap_or(name);
                say(
                    out,
                    &format!(
                        "{line}  (unused since D149: remove it with `fogon sandbox down --remove {project}`)"
                    ),
                );
            }
        }
    }
    Ok(())
}

/// The sandboxes `down` acts on, in the order `sbx` lists them: all of them without a selection;
/// otherwise the named ones and those that mount a `--project` folder.
fn chosen_sandboxes(
    config: &SandboxConfig,
    names: &[String],
    projects: &[String],
) -> Result<Vec<String>, String> {
    let listing = sbx_listing()?;
    let all: Vec<_> = parse_listing(&listing)
        .ok_or("sbx ls --json did not answer with a list of sandboxes")?
        .into_iter()
        .filter(|sandbox| sandbox.name.starts_with(&config.prefix))
        .collect();
    if names.is_empty() && projects.is_empty() {
        return Ok(all.into_iter().map(|s| s.name).collect());
    }
    let mut chosen: Vec<String> = Vec::new();
    for name in names {
        let old = format!("{}{name}", config.prefix);
        let found = [name, &old]
            .into_iter()
            .find(|candidate| all.iter().any(|s| &s.name == *candidate))
            .ok_or_else(|| format!("{name:?} is not a sandbox: see `fogon sandbox status`"))?;
        chosen.push(found.clone());
    }
    for project in projects {
        if !fogon_launcher::config::is_station_name(project) {
            return Err(format!("{project:?} is not a project name"));
        }
        let folder = config.workspaces.join(project);
        let old = config.sandbox_name(project);
        chosen.extend(
            all.iter()
                .filter(|s| s.name == old || s.mounts.contains(&folder))
                .map(|s| s.name.clone()),
        );
    }
    Ok(all
        .into_iter()
        .map(|s| s.name)
        .filter(|name| chosen.contains(name))
        .collect())
}

fn down(
    out: &mut dyn Write,
    config: &SandboxConfig,
    names: &[String],
    projects: &[String],
    remove: bool,
) -> Result<(), String> {
    for name in chosen_sandboxes(config, names, projects)? {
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
