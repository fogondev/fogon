//! The `host` launcher (D120): the agent as a plain process of the user, in its own process
//! group. No isolation: for development and tests, with `fogon-provider-emulator` as the fake
//! agent in CI.

use std::path::PathBuf;

use async_trait::async_trait;
use fogon_core::work::runtime::{Invocation, LaunchError, Launcher, Process};
use tokio::process::Command;

use crate::process::{self, Stop};

/// Variables the agent inherits from the launcher's own environment, besides `pass_env`.
const INHERITED: [&str; 4] = ["PATH", "HOME", "LANG", "TMPDIR"];

/// Runs invocations as local processes.
#[derive(Debug, Clone, Default)]
pub struct HostLauncher {
    /// More variable names to inherit from the launcher's environment: provider and GitHub
    /// credentials are the launcher's configuration (D127), never the orchestrator's.
    pub pass_env: Vec<String>,
    /// Variables to set whatever the invocation says (a test's `GIT_CONFIG_GLOBAL`, say).
    pub extra_env: Vec<(String, String)>,
    /// Directories put before `PATH` (where `claude`, or the emulator, lives).
    pub path_prefix: Vec<PathBuf>,
    /// A development switch: lets a real provider run with its permissions bypassed. Off by
    /// default, so the host (no isolation) only ever runs the provider emulator that way.
    pub allow_real_provider: bool,
}

/// The flags that make a provider skip its own permission prompts.
const BYPASS_FLAGS: [&str; 2] = [
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];
/// The permission mode that skips them.
const BYPASS_MODE: &str = "bypassPermissions";
/// The binary of the scripted stand-in (a link called `claude` resolves to it).
const EMULATOR: &str = "fogon-provider-emulator";
/// The largest `--settings` file read to look for a bypass, in bytes.
const MAX_SETTINGS: u64 = 1024 * 1024;

fn is_bypass_mode(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case(BYPASS_MODE)
}

/// Whether the settings text sets `permissions.defaultMode` to the bypass mode. Fails closed:
/// text that is not strict JSON is one the launcher cannot vouch for, so it counts as a bypass.
fn text_bypass(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).map_or(true, |json| {
        json.pointer("/permissions/defaultMode")
            .and_then(|mode| mode.as_str())
            .is_some_and(is_bypass_mode)
    })
}

/// Whether the settings file bypasses permissions; a file that cannot be read in full, or is too
/// large to be checked, counts as a bypass (it cannot be vouched for).
fn file_bypass(path: &std::path::Path) -> bool {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() <= MAX_SETTINGS => {
            std::fs::read_to_string(path).map_or(true, |text| text_bypass(&text))
        }
        _ => true,
    }
}

/// Whether a `--settings` value (inline JSON or the path of a file, relative to `cwd`) bypasses
/// the permissions or cannot be checked.
fn settings_bypass(value: &str, cwd: &std::path::Path) -> bool {
    if value.trim_start().starts_with('{') {
        text_bypass(value)
    } else {
        file_bypass(&cwd.join(value))
    }
}

/// The settings files of the project the provider reads on its own, whatever the flags say.
const PROJECT_SETTINGS: [&str; 2] = [".claude/settings.json", ".claude/settings.local.json"];

/// Whether a project settings file in `cwd` bypasses the permissions or cannot be checked; a
/// project without the file has nothing to say.
fn project_bypass(cwd: &std::path::Path) -> bool {
    PROJECT_SETTINGS.iter().any(|name| {
        let path = cwd.join(name);
        std::fs::symlink_metadata(&path).is_ok() && file_bypass(&path)
    })
}

/// Whether the arguments tell the provider to skip its permission prompts, in any form it takes.
fn bypasses(args: &[String], cwd: &std::path::Path) -> bool {
    let mut args = args.iter().map(String::as_str).peekable();
    while let Some(arg) = args.next() {
        let bypass = BYPASS_FLAGS.contains(&arg)
            || is_bypass_mode(arg)
            || arg
                .strip_prefix("--permission-mode=")
                .is_some_and(is_bypass_mode)
            || arg
                .strip_prefix("--settings=")
                .is_some_and(|value| settings_bypass(value, cwd))
            || (arg == "--settings"
                && args.peek().is_some_and(|value| settings_bypass(value, cwd)));
        if bypass {
            return true;
        }
    }
    project_bypass(cwd)
}

impl HostLauncher {
    /// Whether the program of `invocation` is the provider emulator: resolved as the launch
    /// will resolve it (the `PATH` of the environment the agent gets, or the path itself, from
    /// its working directory), then canonicalized, so a link or a look-alike earlier in
    /// another `PATH` cannot vouch for it.
    fn is_emulator(&self, invocation: &Invocation) -> bool {
        let given = std::path::Path::new(&invocation.program);
        let mut candidates: Vec<PathBuf> = Vec::new();
        if given.components().count() > 1 {
            candidates.push(invocation.cwd.join(given));
        } else {
            let path = self
                .environment(invocation)
                .into_iter()
                .rev()
                .find(|(name, _)| name == "PATH")
                .map(|(_, value)| value);
            if let Some(path) = path {
                candidates.extend(
                    std::env::split_paths(&path).map(|dir| invocation.cwd.join(dir).join(given)),
                );
            }
        }
        candidates
            .iter()
            .find(|path| path.is_file())
            .and_then(|path| std::fs::canonicalize(path).ok())
            .and_then(|real| real.file_name().map(|name| name == EMULATOR))
            .unwrap_or(false)
    }

    /// The host has no isolation: refuses a real provider told to bypass its permissions.
    fn check_bypass(&self, invocation: &Invocation) -> Result<(), LaunchError> {
        if bypasses(&invocation.args, &invocation.cwd)
            && !self.allow_real_provider
            && !self.is_emulator(invocation)
        {
            return Err(LaunchError(
                "the host launcher does not run a real provider with bypassPermissions (or with settings \
                 it cannot check): use the sbx launcher, or set allow_real_provider for development"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// The environment of a launch: the inherited names, then `extra_env`, then the invocation's.
    fn environment(&self, invocation: &Invocation) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = Vec::new();
        for name in INHERITED
            .iter()
            .copied()
            .chain(self.pass_env.iter().map(String::as_str))
        {
            if let Ok(value) = std::env::var(name) {
                env.push((name.to_owned(), value));
            }
        }
        if !self.path_prefix.is_empty() {
            let mut paths: Vec<PathBuf> = self.path_prefix.clone();
            if let Some(path) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&path));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                env.retain(|(name, _)| name != "PATH");
                env.push(("PATH".to_owned(), joined.to_string_lossy().into_owned()));
            }
        }
        env.extend(self.extra_env.iter().cloned());
        env.extend(invocation.env.iter().map(|(k, v)| (k.clone(), v.clone())));
        env
    }
}

struct GroupStop(u32);

#[async_trait]
impl Stop for GroupStop {
    async fn term(&self) {
        signal_group("TERM", self.0).await;
    }

    async fn kill(&self) {
        signal_group("KILL", self.0).await;
    }
}

async fn signal_group(signal: &str, pgid: u32) {
    process::shell(
        "sh",
        &[
            "-c",
            "kill -s \"$1\" -- \"-$2\" 2>/dev/null",
            "sh",
            signal,
            &pgid.to_string(),
        ],
    )
    .await;
}

#[async_trait]
impl Launcher for HostLauncher {
    async fn launch(&self, invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError> {
        self.check_bypass(invocation)?;
        if !invocation.files.is_empty() {
            // The host has no inside to put files in: its driver writes them itself.
            return Err(LaunchError(
                "the host launcher takes no run files".to_owned(),
            ));
        }
        let mut command = Command::new(&invocation.program);
        command
            .args(&invocation.args)
            .current_dir(&invocation.cwd)
            .env_clear()
            .envs(self.environment(invocation));
        process::spawn(
            command,
            invocation.stdin.clone(),
            |pid| Box::new(GroupStop(pid)),
            None,
        )
    }
}
