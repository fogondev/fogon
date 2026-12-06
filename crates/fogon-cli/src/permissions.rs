//! `fogon permissions install` and `fogon permissions check`: the role permissions of the agent
//! user, generated from the embedded pack.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_claude_code::FsPermissionsInstaller;
use fogon_core::factory::application::{
    InstallOptions, McpSettings, check_role_permissions, install_role_permissions, role_agents,
};
use fogon_core::factory::domain::StackCommands;
use fogon_yaml::EmbeddedBrigadePack;

use crate::say;

/// What `permissions install` was asked for.
pub(crate) struct InstallArgs {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) stack_commands: Option<String>,
    pub(crate) guard: Option<PathBuf>,
    pub(crate) allow_group_writable_guard: bool,
    pub(crate) memory: Option<PathBuf>,
    pub(crate) mcp_server: Option<PathBuf>,
}

/// `$HOME/.fogon` unless `--dir` says otherwise.
fn target_dir(dir: Option<PathBuf>, home: Option<&str>) -> Result<PathBuf, String> {
    match (dir, home) {
        (Some(dir), _) => Ok(dir),
        (None, Some(home)) if !home.is_empty() => Ok(Path::new(home).join(".fogon")),
        (None, _) => Err("--dir is required when HOME is not set".to_owned()),
    }
}

/// The `attribution` key of the factory file (D49) and the agent of each role: attribution is on
/// when there is no file, or no key, and then no role has an agent. A file that exists but does
/// not load is an error, so a typo never turns attribution on silently.
fn factory_settings(
    err: &mut dyn Write,
    config: &Path,
) -> Option<(bool, Vec<fogon_core::factory::domain::Agent>)> {
    if !config.exists() {
        return Some((true, Vec::new()));
    }
    crate::config::load(err, config, &crate::ProcessEnvironment)
        .map(|factory| (factory.attribution(), factory.agents().to_vec()))
}

/// The memory repo path the servers get, canonical and under the canonical `<home>/.fogon/`
/// (the write barrier: `.fogon` is a location the guard protects from every role's writes).
fn memory_path(
    memory: Option<PathBuf>,
    env_memory: Option<String>,
    home: Option<&str>,
) -> Result<PathBuf, String> {
    let home = home.filter(|home| !home.is_empty());
    let chosen = match (memory, env_memory.filter(|path| !path.is_empty()), home) {
        (Some(path), _, _) => path,
        (None, Some(path), _) => PathBuf::from(path),
        (None, None, Some(home)) => Path::new(home).join(".fogon/memory"),
        (None, None, None) => return Err("--memory is required when HOME is not set".to_owned()),
    };
    let home = home.ok_or("HOME is not set: cannot tell where `.fogon` is")?;
    let barrier = Path::new(home)
        .join(".fogon")
        .canonicalize()
        .map_err(|error| format!("{home}/.fogon: {error}"))?;
    let canonical = chosen
        .canonicalize()
        .map_err(|error| format!("--memory {}: {error}", chosen.display()))?;
    if canonical.starts_with(&barrier) && canonical != barrier {
        Ok(canonical)
    } else {
        Err(format!(
            "--memory {} is outside {}: the memory repo must sit where the guard protects it",
            canonical.display(),
            barrier.display()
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

/// Installs; returns the exit code. `config` is the factory file, read for `attribution`.
pub(crate) fn install(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: InstallArgs,
    config: &Path,
    home: Option<&str>,
) -> ExitCode {
    let Some((attribution, agents)) = factory_settings(err, config) else {
        return ExitCode::FAILURE;
    };
    let options = (|| {
        let dir = target_dir(args.dir, home)?;
        let stack = StackCommands::parse(args.stack_commands.as_deref().unwrap_or(""))
            .map_err(|error| error.to_string())?;
        let guard = match args.guard {
            Some(guard) => guard,
            None => std::env::current_exe()
                .and_then(|path| path.canonicalize())
                .map_err(|error| format!("cannot find the running executable: {error}"))?,
        };
        let mcp = McpSettings {
            server: mcp_server_path(args.mcp_server)?,
            memory: memory_path(args.memory, std::env::var("FOGON_MEMORY_PATH").ok(), home)?,
            agents: role_agents(&agents).map_err(|error| error.to_string())?,
        };
        Ok::<_, String>(InstallOptions {
            dir,
            guard,
            stack_commands: stack,
            allow_group_writable_guard: args.allow_group_writable_guard,
            attribution,
            mcp: Some(mcp),
        })
    })();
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
