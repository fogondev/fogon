//! The `sbx` launcher (D82, D120): the agent runs inside the project's Docker Sandboxes microVM
//! with `sbx exec`, in a process group of its own, so a cancel ends it and every tool it started.
//! The run's environment travels in a private env file, never on a command line.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use fogon_core::work::runtime::{Invocation, LaunchError, Launcher, Process};
use tokio::process::Command;

use crate::env_file::{self, EnvFile};
use crate::process::{self, Stop};
use crate::shim::{RunEnv, merge_env_lines};

/// The variable that names the run, inside the sandbox too: the pid file is keyed by it.
const RUN_ID_VAR: &str = "FOGON_RUN_ID";

/// How an `sbx` launcher reaches its sandbox.
#[derive(Debug, Clone)]
pub struct SbxLauncher {
    /// The `sbx` program.
    pub program: String,
    /// The project's sandbox (`fogon-fogon`).
    pub sandbox: String,
    /// The only host path the sandboxes see, mounted at the same path: a run directory must be
    /// inside it.
    pub workspaces: PathBuf,
    /// The private directory of the per-run env files.
    pub env_dir: PathBuf,
    /// The user's home, whose owner must own `env_dir`.
    pub home: PathBuf,
    /// `sandbox.env`: the provider's credentials, as `NAME=value` lines (optional).
    pub env_file: Option<PathBuf>,
    /// Names of host variables to pass into the sandbox as well.
    pub pass_env: Vec<String>,
}

/// What one launch asks of `sbx`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbxPlan {
    /// The arguments of `sbx` (without the program).
    pub args: Vec<String>,
    /// The id the in-sandbox process records its pid under.
    pub run_id: String,
    /// Where the env file goes.
    pub env_file: PathBuf,
    /// The env file's lines (names only in its `Debug`).
    pub env: RunEnv,
}

/// Keeps the characters of an id that are safe in a file name and a shell script.
fn safe_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(64)
        .collect()
}

impl SbxLauncher {
    /// The plan of one launch. `sandbox_env` is the text of `sandbox.env`; `host_env` looks up a
    /// host variable of `pass_env`. Pure: the caller does the I/O.
    ///
    /// # Errors
    /// A message when the run directory is outside the mounted workspaces, or a value cannot go
    /// in an env file.
    pub fn plan(
        &self,
        invocation: &Invocation,
        sandbox_env: Option<&str>,
        host_env: &dyn Fn(&str) -> Option<String>,
        fallback_id: &str,
    ) -> Result<SbxPlan, String> {
        if !invocation.cwd.starts_with(&self.workspaces) {
            return Err(format!(
                "the run directory {} is outside {}, the only host path the sandboxes see",
                invocation.cwd.display(),
                self.workspaces.display()
            ));
        }
        let run_id = Some(safe_id(
            invocation.env.get(RUN_ID_VAR).map_or("", String::as_str),
        ))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| safe_id(fallback_id));
        let mut pairs: Vec<(String, String)> = Vec::new();
        for name in &self.pass_env {
            if let Some(value) = host_env(name) {
                pairs.push((name.clone(), value));
            }
        }
        pairs.extend(
            invocation
                .env
                .iter()
                .filter(|(name, _)| name.as_str() != RUN_ID_VAR)
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        pairs.push((RUN_ID_VAR.to_owned(), run_id.clone()));
        let lines = merge_env_lines(sandbox_env, &pairs).map_err(|e| e.to_string())?;
        let env_file = self.env_dir.join(format!("{run_id}.env"));
        let mut args = vec!["exec".to_owned()];
        if invocation.stdin.is_some() {
            args.push("-i".to_owned());
        }
        args.extend([
            "-w".to_owned(),
            invocation.cwd.display().to_string(),
            "--env-file".to_owned(),
            env_file.display().to_string(),
            self.sandbox.clone(),
        ]);
        // A session of its own, so a stop ends the agent and every tool it started; the pid file
        // is how `Stop` finds it, because ending `sbx exec` does not end the process inside.
        args.extend(
            [
                "setsid",
                "-w",
                "sh",
                "-c",
                "echo $$ > \"/tmp/fogon-run-$FOGON_RUN_ID.pid\"; exec \"$@\"",
                "fogon-run",
            ]
            .map(str::to_owned),
        );
        args.push(invocation.program.clone());
        args.extend(invocation.args.iter().cloned());
        Ok(SbxPlan {
            args,
            run_id,
            env_file,
            env: RunEnv::from_lines(lines),
        })
    }
}

struct SandboxStop {
    program: String,
    sandbox: String,
    run_id: String,
    local_pid: u32,
}

impl SandboxStop {
    async fn signal(&self, signal: &str) {
        let script = format!(
            "f=/tmp/fogon-run-{id}.pid; [ -f \"$f\" ] || exit 0; p=$(cat \"$f\"); \
             kill -{signal} -- \"-$p\" 2>/dev/null; [ {signal} = KILL ] && rm -f \"$f\"; exit 0",
            id = self.run_id
        );
        process::shell(&self.program, &["exec", &self.sandbox, "sh", "-c", &script]).await;
    }
}

#[async_trait]
impl Stop for SandboxStop {
    async fn term(&self) {
        self.signal("TERM").await;
    }

    async fn kill(&self) {
        self.signal("KILL").await;
        // The local `sbx exec` ends with the process inside; make sure it does.
        process::shell(
            "sh",
            &[
                "-c",
                "kill -s KILL -- \"-$1\" 2>/dev/null",
                "sh",
                &self.local_pid.to_string(),
            ],
        )
        .await;
    }
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

#[async_trait]
impl Launcher for SbxLauncher {
    async fn launch(&self, invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let sandbox_env = self.env_file.as_deref().and_then(read);
        let plan = self
            .plan(
                invocation,
                sandbox_env.as_deref(),
                &|name| std::env::var(name).ok(),
                &format!("p{}-{nanos}", std::process::id()),
            )
            .map_err(LaunchError)?;
        env_file::prepare_dir(&self.env_dir, &self.home).map_err(LaunchError)?;
        env_file::sweep(&self.env_dir, env_file::STALE_AFTER);
        let file: EnvFile =
            env_file::write(&plan.env_file, &plan.env.render()).map_err(LaunchError)?;
        let mut command = Command::new(&self.program);
        command.args(&plan.args);
        let (program, sandbox, run_id) = (
            self.program.clone(),
            self.sandbox.clone(),
            plan.run_id.clone(),
        );
        // The env file lives as long as the process: the guard drops (and deletes it) at its end.
        process::spawn(
            command,
            invocation.stdin.clone(),
            move |local_pid| {
                Box::new(SandboxStop {
                    program,
                    sandbox,
                    run_id,
                    local_pid,
                })
            },
            Some(Box::new(file)),
        )
    }
}
