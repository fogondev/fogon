//! `fogon permissions install` and `fogon permissions check`: the role permissions of the agent
//! user, generated from the embedded pack.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_claude_code::FsPermissionsInstaller;
use fogon_core::factory::application::{
    InstallOptions, check_role_permissions, install_role_permissions,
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
}

/// `$HOME/.fogon` unless `--dir` says otherwise.
fn target_dir(dir: Option<PathBuf>, home: Option<&str>) -> Result<PathBuf, String> {
    match (dir, home) {
        (Some(dir), _) => Ok(dir),
        (None, Some(home)) if !home.is_empty() => Ok(Path::new(home).join(".fogon")),
        (None, _) => Err("--dir is required when HOME is not set".to_owned()),
    }
}

/// The `attribution` key of the factory file (D49): on when there is no file, or no key. A file
/// that exists but does not load is an error, so a typo never turns attribution on silently.
fn attribution_setting(err: &mut dyn Write, config: &Path) -> Option<bool> {
    if !config.exists() {
        return Some(true);
    }
    crate::config::load(err, config, &crate::ProcessEnvironment)
        .map(|factory| factory.attribution())
}

/// Installs; returns the exit code. `config` is the factory file, read for `attribution`.
pub(crate) fn install(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: InstallArgs,
    config: &Path,
    home: Option<&str>,
) -> ExitCode {
    let Some(attribution) = attribution_setting(err, config) else {
        return ExitCode::FAILURE;
    };
    let options = (|| {
        let stack = StackCommands::parse(args.stack_commands.as_deref().unwrap_or(""))
            .map_err(|error| error.to_string())?;
        let guard = match args.guard {
            Some(guard) => guard,
            None => std::env::current_exe()
                .and_then(|path| path.canonicalize())
                .map_err(|error| format!("cannot find the running executable: {error}"))?,
        };
        Ok::<_, String>(InstallOptions {
            dir: target_dir(args.dir, home)?,
            guard,
            stack_commands: stack,
            allow_group_writable_guard: args.allow_group_writable_guard,
            attribution,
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
