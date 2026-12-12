//! `fogon permissions install` and `fogon permissions check`: the permissions of each project's
//! agent (D105), generated into `<dir>/stations/<station>/`.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_claude_code::{FsPermissionsInstaller, FsSkillInstaller};
use fogon_core::factory::application::{
    CredentialStore, DeclarativeTarget, Environment, InstallOptions, MachinePaths, McpSettings,
    ProjectAgent, ProjectsView, SkillError, check_permissions, install_inputs, install_inputs_over,
    install_permissions, install_skills,
};
use fogon_core::factory::domain::{Factory, OrchestratorMode, StackCommands};
use fogon_core::work::domain::Project;
use fogon_yaml::EmbeddedSkillPack;

use crate::say;

/// What `permissions install` was asked for.
pub(crate) struct InstallArgs {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) stack_commands: Option<String>,
    pub(crate) guard: Option<PathBuf>,
    pub(crate) allow_group_writable_guard: bool,
    pub(crate) memory: Option<PathBuf>,
    pub(crate) state: Option<PathBuf>,
    pub(crate) mcp_server: Option<PathBuf>,
    /// `--no-os-sandbox`: the agents run inside a microVM (D82).
    pub(crate) no_os_sandbox: bool,
    /// D83: every agent's policy opens its command allow-list.
    pub(crate) open_commands: bool,
}

/// `$HOME/.fogon` unless `--dir` says otherwise.
fn target_dir(dir: Option<PathBuf>, home: Option<&str>) -> Result<PathBuf, String> {
    match (dir, home) {
        (Some(dir), _) => Ok(dir),
        (None, Some(home)) if !home.is_empty() => Ok(Path::new(home).join(".fogon")),
        (None, _) => Err("--dir is required when HOME is not set".to_owned()),
    }
}

/// The factory file, when there is one. A file that exists but does not load is an error, so a
/// typo never turns attribution on silently. Without a file: attribution on, no agents, no stack
/// commands.
fn factory_file(err: &mut dyn Write, config: &Path) -> Result<Option<Factory>, ()> {
    if !config.exists() {
        return Ok(None);
    }
    crate::config::load(err, config, &crate::ProcessEnvironment)
        .map(Some)
        .ok_or(())
}

/// Brasa's database the servers get: under the canonical `<home>/.fogon/` (C1 and D68: the guard
/// and the sandbox keep every agent out of it). The default, `<home>/.fogon/brasa/memory.db`, gets
/// its directory created (mode 0700); a chosen path's directory must exist. An existing path is
/// resolved, so a link out of `.fogon` is refused.
fn memory_path(
    memory: Option<PathBuf>,
    env_memory: Option<String>,
    home: Option<&str>,
) -> Result<PathBuf, String> {
    let home = home.filter(|home| !home.is_empty());
    let (chosen, default) = match (memory, env_memory.filter(|path| !path.is_empty()), home) {
        (Some(path), _, _) => (path, false),
        (None, Some(path), _) => (PathBuf::from(path), false),
        (None, None, Some(home)) => (Path::new(home).join(".fogon/brasa/memory.db"), true),
        (None, None, None) => return Err("--memory is required when HOME is not set".to_owned()),
    };
    let home = home.ok_or("HOME is not set: cannot tell where `.fogon` is")?;
    let barrier = Path::new(home)
        .join(".fogon")
        .canonicalize()
        .map_err(|error| format!("{home}/.fogon: {error}"))?;
    let fail = |error: std::io::Error| format!("--memory {}: {error}", chosen.display());
    let resolved = if chosen.exists() {
        chosen.canonicalize().map_err(fail)?
    } else {
        let (Some(parent), Some(name)) = (chosen.parent(), chosen.file_name()) else {
            return Err(format!("--memory {}: not a file path", chosen.display()));
        };
        if default && !parent.exists() {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(parent)
                .map_err(fail)?;
        }
        parent.canonicalize().map_err(fail)?.join(name)
    };
    if !resolved.starts_with(&barrier) || resolved == barrier {
        return Err(format!(
            "--memory {} is outside {}: Brasa's database must sit where the guard protects it",
            resolved.display(),
            barrier.display()
        ));
    }
    if resolved.is_dir() {
        return Err(format!(
            "--memory {}: a directory, not Brasa's database file",
            resolved.display()
        ));
    }
    Ok(resolved)
}

/// The state database the problem reports go to: the option, then `$FOGON_STATE_PATH`, then
/// `<home>/.fogon/state.db`, the same decision `fogond` makes. It must be absolute: the agents'
/// servers run from other directories.
fn state_path(
    state: Option<PathBuf>,
    env_state: Option<std::ffi::OsString>,
    home: Option<&str>,
) -> Result<PathBuf, String> {
    let path = fogon_sqlite::resolve_state_path(
        state,
        env_state,
        home.filter(|home| !home.is_empty()).map(PathBuf::from),
    )
    .map_err(|error| format!("--state: {error}"))?;
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(format!(
            "--state {}: must be an absolute path",
            path.display()
        ))
    }
}

/// `fogon-mcp` next to this executable unless `--mcp-server` says otherwise.
fn mcp_server_path(chosen: Option<PathBuf>) -> Result<PathBuf, String> {
    let path = match chosen {
        Some(path) => path,
        None => std::env::current_exe()
            .map_err(|error| format!("cannot find the running executable: {error}"))?
            .with_file_name("fogon-mcp"),
    };
    path.canonicalize()
        .map_err(|error| format!("--mcp-server {}: {error}", path.display()))
}

/// The inputs of an install: the factory's (when there is one) and the machine's, with the
/// `--stack-commands` flag over the factory's list.
fn install_options(
    args: InstallArgs,
    factory: Option<&Factory>,
    held: Option<&[Project]>,
    home: Option<&str>,
) -> Result<InstallOptions, String> {
    let dir = target_dir(args.dir, home)?;
    let stack = args
        .stack_commands
        .as_deref()
        .map(StackCommands::parse)
        .transpose()
        .map_err(|error| error.to_string())?;
    let guard = match args.guard {
        Some(guard) => guard,
        None => std::env::current_exe()
            .and_then(|path| path.canonicalize())
            .map_err(|error| format!("cannot find the running executable: {error}"))?,
    };
    let machine = MachinePaths {
        dir,
        guard,
        mcp_server: mcp_server_path(args.mcp_server)?,
        memory: memory_path(args.memory, std::env::var("FOGON_MEMORY_PATH").ok(), home)?,
        state: state_path(args.state, std::env::var_os("FOGON_STATE_PATH"), home)?,
        allow_group_writable_guard: args.allow_group_writable_guard,
    };
    let (os_sandbox, open_commands) = (!args.no_os_sandbox, args.open_commands);
    match factory {
        Some(factory) => {
            // The projects the orchestrator holds when it could be read, joined with the repo
            // file's facts as the daemon's readers do; else the factory's own list.
            let mut options = match held {
                Some(held) => {
                    let stations = ProjectsView::of_orchestrator(held, factory).stations();
                    install_inputs_over(factory, stations, machine, stack)
                }
                None => install_inputs(factory, machine, stack),
            }
            .map_err(|error| error.to_string())?;
            options.os_sandbox = os_sandbox;
            options.open_commands = open_commands;
            Ok(options)
        }
        None => Ok(InstallOptions {
            project_agents: Vec::new(),
            dir: machine.dir,
            guard: machine.guard,
            stack_commands: stack.unwrap_or_default(),
            allow_group_writable_guard: machine.allow_group_writable_guard,
            attribution: true,
            mcp: Some(McpSettings {
                projects: BTreeMap::new(),
                server: machine.mcp_server,
                memory: machine.memory,
                state: machine.state,
            }),
            orchestrator_host: None,
            allow: BTreeMap::new(),
            os_sandbox,
            open_commands,
        }),
    }
}

/// Installs the skill pack (D99) into the Claude Code configuration directory of every project's
/// agent (D105).
fn install_station_skills(
    out: &mut dyn Write,
    dir: &Path,
    project_agents: &[ProjectAgent],
) -> Result<(), SkillError> {
    let config_dirs: Vec<PathBuf> = project_agents
        .iter()
        .map(|agent| dir.join("stations").join(&agent.station).join("claude"))
        .collect();
    for report in install_skills(&EmbeddedSkillPack, &FsSkillInstaller, &config_dirs)? {
        for path in &report.written {
            say(out, &format!("wrote {}", path.display()));
        }
        for path in &report.removed {
            say(out, &format!("removed {}", path.display()));
        }
    }
    Ok(())
}

/// The projects the orchestrator of `factory` holds, when this command can read them: a local
/// one whose state database exists, or a remote one the token of this machine reaches. When it
/// cannot, it says so and the install goes on with the factory's own projects.
fn held_projects(
    err: &mut dyn Write,
    factory: &Factory,
    state: Option<&Path>,
    (env, store): (&dyn Environment, &dyn CredentialStore),
) -> Option<Vec<Project>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let read = |target: &dyn DeclarativeTarget| runtime.block_on(target.projects());
    let held = match factory.orchestrator().mode() {
        OrchestratorMode::Local => {
            let path = state.filter(|path| path.exists())?;
            let local = runtime.block_on(fogon_app::open_local_config(path)).ok()?;
            read(&local.sync_target())
        }
        OrchestratorMode::Remote => {
            let url = factory.orchestrator().url().unwrap_or_default();
            let mut refused = Vec::new();
            let Some(remote) = crate::config::connect(&mut refused, url, env, store) else {
                say(
                    err,
                    "warning: no credentials for the orchestrator on this machine: installing the factory's own projects",
                );
                return None;
            };
            read(&remote.client)
        }
    };
    match held {
        Ok(held) => Some(held),
        Err(error) => {
            say(
                err,
                &format!(
                    "warning: the orchestrator's projects could not be read ({error}): installing the factory's own"
                ),
            );
            None
        }
    }
}

/// Installs; returns the exit code. `config` is the factory file, read for `attribution`, the
/// agents and the stack commands.
pub(crate) fn install(
    (out, err): (&mut dyn Write, &mut dyn Write),
    args: InstallArgs,
    config: &Path,
    home: Option<&str>,
    ports: (&dyn Environment, &dyn CredentialStore),
) -> ExitCode {
    let Ok(factory) = factory_file(err, config) else {
        return ExitCode::FAILURE;
    };
    let from_flag = args.stack_commands.is_some();
    let state = state_path(
        args.state.clone(),
        std::env::var_os("FOGON_STATE_PATH"),
        home,
    )
    .ok();
    let held = factory
        .as_ref()
        .and_then(|factory| held_projects(err, factory, state.as_deref(), ports));
    let options = install_options(args, factory.as_ref(), held.as_deref(), home);
    let options = match options {
        Ok(options) => options,
        Err(message) => {
            say(err, &format!("error: {message}"));
            return ExitCode::FAILURE;
        }
    };
    match install_permissions(&FsPermissionsInstaller, &options) {
        Ok(report) => {
            say(out, &format!("installed into {}", options.dir.display()));
            for path in &report.written {
                say(out, &format!("wrote {}", path.display()));
            }
            say(out, &format!("hook: {}", report.hook_command));
            if let Err(error) = install_station_skills(out, &options.dir, &options.project_agents) {
                say(err, &format!("error: {error}"));
                return ExitCode::FAILURE;
            }
            let source = match (from_flag, factory.is_some()) {
                (true, _) => "--stack-commands",
                (false, true) => "factory",
                (false, false) => "none",
            };
            let used = if factory.is_some() {
                config.display().to_string()
            } else {
                "none".to_owned()
            };
            say(
                out,
                &format!(
                    "factory file: {used}; stack commands ({source}): {}",
                    options.stack_commands.names().join(",")
                ),
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// Checks for drift; returns the exit code.
pub(crate) fn check(
    out: &mut dyn Write,
    err: &mut dyn Write,
    dir: Option<PathBuf>,
    home: Option<&str>,
) -> ExitCode {
    let dir = match target_dir(dir, home) {
        Ok(dir) => dir,
        Err(message) => {
            say(err, &format!("error: {message}"));
            return ExitCode::FAILURE;
        }
    };
    match check_permissions(&FsPermissionsInstaller, &dir) {
        Ok(drift) if drift.is_empty() => {
            say(
                out,
                &format!("ok: permissions match fogon {}", env!("CARGO_PKG_VERSION")),
            );
            ExitCode::SUCCESS
        }
        Ok(drift) => {
            for problem in drift {
                say(err, &problem.0);
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod state_path_tests {
    use super::*;

    #[test]
    fn the_state_database_is_the_option_then_the_variable_then_the_home_default() {
        let chosen = state_path(
            Some("/a/state.db".into()),
            Some("/b/state.db".into()),
            Some("/h"),
        );
        assert_eq!(chosen, Ok(PathBuf::from("/a/state.db")));
        let env = state_path(None, Some("/b/state.db".into()), Some("/h"));
        assert_eq!(env, Ok(PathBuf::from("/b/state.db")));
        let home = state_path(None, None, Some("/h"));
        assert_eq!(home, Ok(PathBuf::from("/h/.fogon/state.db")));
    }

    #[test]
    fn a_relative_path_or_no_home_is_refused() {
        assert!(
            state_path(Some("state.db".into()), None, Some("/h"))
                .unwrap_err()
                .contains("absolute")
        );
        assert!(
            state_path(None, None, None)
                .unwrap_err()
                .contains("--state")
        );
        assert!(state_path(None, None, Some("")).is_err());
    }
}
