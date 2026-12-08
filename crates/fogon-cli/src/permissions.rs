//! `fogon permissions install` and `fogon permissions check`: the role permissions of the agent
//! user, generated from the embedded pack.

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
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
fn factory_settings(err: &mut dyn Write, config: &Path) -> Option<FactorySettings> {
    if !config.exists() {
        return Some(FactorySettings {
            attribution: true,
            agents: Vec::new(),
            orchestrator_host: None,
            repos: Vec::new(),
        });
    }
    crate::config::load(err, config, &crate::ProcessEnvironment).map(|factory| FactorySettings {
        attribution: factory.attribution(),
        agents: factory.agents().to_vec(),
        orchestrator_host: host_of(factory.orchestrator().url()),
        repos: factory
            .projects()
            .iter()
            .flat_map(|project| project.repos.iter().filter(|repo| repo.home))
            .map(|repo| repo.url.clone())
            .collect(),
    })
}

/// What an install takes from the factory file.
struct FactorySettings {
    attribution: bool,
    agents: Vec<fogon_core::factory::domain::Agent>,
    /// The orchestrator's host, for the roles' sandbox (D68).
    orchestrator_host: Option<String>,
    /// Each project's home repository, cloned before every turn (D70).
    repos: Vec<String>,
}

/// The host of an `http(s)://host[:port]/...` URL; `None` for anything else.
fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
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

/// Installs; returns the exit code. `config` is the factory file, read for `attribution`.
pub(crate) fn install(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: InstallArgs,
    config: &Path,
    home: Option<&str>,
) -> ExitCode {
    let Some(FactorySettings {
        attribution,
        agents,
        orchestrator_host,
        repos,
    }) = factory_settings(err, config)
    else {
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
            orchestrator_host,
            repos,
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

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn the_host_of_an_orchestrator_url() {
        for (url, host) in [
            ("https://m.example.com", Some("m.example.com")),
            ("https://M.Example.com:8443/api?x=1", Some("m.example.com")),
            ("http://user@10.0.0.5:8090/", Some("10.0.0.5")),
            ("ftp://m.example.com", None),
            ("https://", None),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
    }
}
