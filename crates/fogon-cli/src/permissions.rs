//! `fogon permissions install` and `fogon permissions check`: the role permissions of the agent
//! user, generated from the embedded pack.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_claude_code::{FsPermissionsInstaller, FsSkillInstaller};
use fogon_core::factory::application::{
    CiGateSettings, InstallOptions, MachinePaths, McpSettings, ProjectAgent, SkillError,
    check_role_permissions, install_inputs, install_role_permissions, install_skills,
};
use fogon_core::factory::domain::{AgentState, Factory, ProjectState, Role, StackCommands};
use fogon_core::workflow::domain::transitions::WorkflowPolicy;
use fogon_yaml::{EmbeddedBrigadePack, EmbeddedSkillPack};

use crate::say;

/// What `permissions install` was asked for.
pub(crate) struct InstallArgs {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) stack_commands: Option<String>,
    pub(crate) guard: Option<PathBuf>,
    pub(crate) allow_group_writable_guard: bool,
    pub(crate) memory: Option<PathBuf>,
    pub(crate) mcp_server: Option<PathBuf>,
    /// The global `--state`: where `fogon sync` recorded the ids the `ci-gate` role needs.
    pub(crate) state: Option<PathBuf>,
    /// `--no-os-sandbox`: the roles run inside a microVM (D82).
    pub(crate) no_os_sandbox: bool,
    /// D83: every role's policy opens its command allow-list.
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
/// and the sandbox keep every role out of it). The default, `<home>/.fogon/brasa/memory.db`, gets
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
    err: &mut dyn Write,
    args: InstallArgs,
    factory: Option<&Factory>,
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
        allow_group_writable_guard: args.allow_group_writable_guard,
    };
    let (state, os_sandbox, open_commands) = (args.state, !args.no_os_sandbox, args.open_commands);
    match factory {
        Some(factory) => {
            let mut options =
                install_inputs(factory, machine, stack).map_err(|error| error.to_string())?;
            // The agent of a project has no CI gate role and no workflow rules (D105).
            if options.project_agents.is_empty() {
                let mut synced = || synced(factory, state.clone());
                options.ci_gate = ci_gate_inputs(factory, &mut synced)?;
                options.workflow = workflow_inputs(err, factory, &mut synced);
            }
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
                project: String::new(),
                agents: BTreeMap::new(),
            }),
            orchestrator_host: None,
            repos: Vec::new(),
            ci_gate: None,
            workflow: None,
            allow: BTreeMap::new(),
            os_sandbox,
            open_commands,
        }),
    }
}

/// The first executable called `gh` on this user's `PATH`, as an absolute path.
fn find_gh(path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path?)
        .map(|dir| dir.join("gh"))
        .filter(|candidate| candidate.is_absolute())
        .find(|candidate| {
            candidate
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .and_then(|candidate| candidate.canonicalize().ok())
}

/// The agents and projects `fogon sync` recorded for this factory's orchestrator.
fn synced(
    factory: &Factory,
    state: Option<PathBuf>,
) -> Result<(Vec<AgentState>, Vec<ProjectState>), String> {
    use fogon_core::factory::application::{StateStore, sync_scope};
    let scope = sync_scope(
        &fogon_multica::destination_of(factory.orchestrator().url()),
        factory.orchestrator().workspace(),
    )
    .map_err(|error| error.to_string())?;
    let path = fogon_sqlite::resolve_state_path(
        state,
        std::env::var_os("FOGON_STATE_PATH"),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "could not start the async runtime".to_owned())?;
    runtime.block_on(async {
        let store = fogon_sqlite::SqliteStateStore::open(&path)
            .await
            .map_err(|error| format!("{error}: run fogon sync first"))?;
        let agents = store.agents(&scope).await.map_err(|e| e.to_string())?;
        let projects = store.projects(&scope).await.map_err(|e| e.to_string())?;
        Ok((agents, projects))
    })
}

/// What the `ci-gate` hook needs (D76), from the ids `fogon sync` recorded; `None` when no
/// project runs the CI gate. Its inputs are required: a missing one refuses the install.
fn ci_gate_inputs(
    factory: &Factory,
    synced: &mut dyn FnMut() -> Result<(Vec<AgentState>, Vec<ProjectState>), String>,
) -> Result<Option<CiGateSettings>, String> {
    use fogon_core::factory::application::ci_gate_settings;
    use fogon_core::factory::domain::IntegrationGate;
    if factory
        .projects()
        .iter()
        .all(|project| project.integration_gate != IntegrationGate::Ci)
    {
        return Ok(None);
    }
    let gh = find_gh(std::env::var_os("PATH").as_deref())
        .ok_or("gh was not found on PATH: the ci-gate role needs it (D76)")?;
    let (agents, projects) = synced()?;
    ci_gate_settings(factory, &agents, &projects, gh).map_err(|error| error.to_string())
}

/// The `workflow` block of every policy (ADR 0019) from the recorded state. Without a usable state
/// the install goes on with the guard's transition rule off, and says so: `fogon sync` first, then
/// install again.
fn workflow_inputs(
    err: &mut dyn Write,
    factory: &Factory,
    synced: &mut dyn FnMut() -> Result<(Vec<AgentState>, Vec<ProjectState>), String>,
) -> Option<WorkflowPolicy> {
    use fogon_core::factory::application::{BrigadePack, workflow_policy};
    if factory.projects().is_empty() {
        return None;
    }
    let found = synced().and_then(|(agents, projects)| {
        let template = EmbeddedBrigadePack
            .workflow_template()
            .map_err(|error| error.to_string())?;
        workflow_policy(factory, &template, &agents, &projects).map_err(|error| error.to_string())
    });
    found.unwrap_or_else(|reason| {
        say(
            err,
            &format!("warning: the guard's transition rule is off: {reason}"),
        );
        None
    })
}

/// Installs the skill pack (D99) into the Claude Code configuration directory of every project's
/// agent (D105), or of every role that runs a model on the old brigade path: the mechanical CI
/// gate has none to load a skill.
fn install_role_skills(
    out: &mut dyn Write,
    dir: &Path,
    project_agents: &[ProjectAgent],
) -> Result<(), SkillError> {
    let stations: Vec<String> = if project_agents.is_empty() {
        Role::ALL
            .into_iter()
            .filter(|role| *role != Role::CiGate)
            .map(|role| role.id().to_owned())
            .collect()
    } else {
        project_agents.iter().map(|a| a.station.clone()).collect()
    };
    let config_dirs: Vec<PathBuf> = stations
        .iter()
        .map(|station| dir.join("roles").join(station).join("claude"))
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

/// Installs; returns the exit code. `config` is the factory file, read for `attribution`, the
/// agents and the stack commands.
pub(crate) fn install(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: InstallArgs,
    config: &Path,
    home: Option<&str>,
) -> ExitCode {
    let Ok(factory) = factory_file(err, config) else {
        return ExitCode::FAILURE;
    };
    let from_flag = args.stack_commands.is_some();
    let options = install_options(err, args, factory.as_ref(), home);
    let options = match options {
        Ok(options) => options,
        Err(message) => {
            say(err, &format!("error: {message}"));
            return ExitCode::FAILURE;
        }
    };
    match install_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, &options) {
        Ok(report) => {
            say(out, &format!("installed into {}", options.dir.display()));
            for path in &report.written {
                say(out, &format!("wrote {}", path.display()));
            }
            say(out, &format!("hook: {}", report.hook_command));
            if let Err(error) = install_role_skills(out, &options.dir, &options.project_agents) {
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
    match check_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, &dir) {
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
