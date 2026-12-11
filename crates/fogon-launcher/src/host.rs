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
const BYPASS_FLAGS: [&str; 2] = ["bypassPermissions", "--dangerously-skip-permissions"];
/// The binary of the scripted stand-in (a link called `claude` resolves to it).
const EMULATOR: &str = "fogon-provider-emulator";

impl HostLauncher {
    /// Whether `program` (looked up in `path_prefix`, then `PATH`) is the provider emulator.
    fn is_emulator(&self, program: &str) -> bool {
        let given = std::path::Path::new(program);
        let mut candidates: Vec<PathBuf> = Vec::new();
        if given.components().count() > 1 {
            candidates.push(given.to_path_buf());
        } else {
            let mut dirs = self.path_prefix.clone();
            if let Some(path) = std::env::var_os("PATH") {
                dirs.extend(std::env::split_paths(&path));
            }
            candidates.extend(dirs.into_iter().map(|dir| dir.join(program)));
        }
        candidates
            .iter()
            .find_map(|path| std::fs::canonicalize(path).ok())
            .and_then(|real| real.file_name().map(|name| name == EMULATOR))
            .unwrap_or(false)
    }

    /// The host has no isolation: refuses a real provider told to bypass its permissions.
    fn check_bypass(&self, invocation: &Invocation) -> Result<(), LaunchError> {
        let bypasses = invocation
            .args
            .iter()
            .any(|arg| BYPASS_FLAGS.contains(&arg.as_str()));
        if bypasses && !self.allow_real_provider && !self.is_emulator(&invocation.program) {
            return Err(LaunchError(
                "the host launcher does not run a real provider with bypassPermissions: \
                 use the sbx launcher, or set allow_real_provider for development"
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
