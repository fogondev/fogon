//! The `docker` launcher (D120, D125): the agent runs in a hardened container of its own, one per
//! run, for the servers where `sbx` has no KVM to use. The container runs as the image's non-root
//! user with every capability dropped, `no-new-privileges`, a read-only root (writable `tmpfs`
//! for `/tmp` and the home), CPU, memory and process limits, and no Docker socket. It sees two
//! mounts: the ticket's workspace and the provider's login volume.
//!
//! The run's environment travels in a private env file, never on a command line. The runtime's
//! tool gateway is reachable as `host.docker.internal` (`--add-host ...:host-gateway` makes the
//! name work on Linux too). The network is Docker's default bridge for now; an egress proxy (a
//! network of its own with an allow-list) is the follow-up, and `network` already names it.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use fogon_core::work::runtime::{Invocation, LaunchError, Launcher, Process};
use tokio::process::Command;

use crate::env_file::{self, EnvFile};
use crate::process::{self, Stop};
use crate::shim::{RunEnv, merge_env_lines};

/// The variable that names the run, inside the container too.
const RUN_ID_VAR: &str = "FOGON_RUN_ID";
/// The agent's home inside the container: a `tmpfs`, so the read-only root stays read-only.
const HOME: &str = "/home/agent";
/// Where the provider keeps its login (Claude Code's config directory), a named volume.
const LOGIN_DIR: &str = "/home/agent/.claude";
/// The name under which a container reaches the machine of its runtime.
const HOST_NAME: &str = "host.docker.internal";

/// How a `docker` launcher runs its containers.
#[derive(Debug, Clone)]
pub struct DockerLauncher {
    /// The `docker` program.
    pub program: String,
    /// The agent image (`deploy/agent.Dockerfile`): the provider CLI, `fogon-mcp` and the tools.
    pub image: String,
    /// `--user` (`uid:gid`); `None` keeps the image's own non-root user.
    pub user: Option<String>,
    /// `--cpus`.
    pub cpus: String,
    /// `--memory` (and `--memory-swap`: no swap beyond it).
    pub memory: String,
    /// `--pids-limit`.
    pub pids_limit: u32,
    /// `--network`: `bridge` for now; the egress-proxy network later.
    pub network: String,
    /// `--runtime` (`runsc` for gVisor); `None` is the daemon's default.
    pub runtime: Option<String>,
    /// The named volume of the provider's login, mounted at `~/.claude`; `None` mounts none (the
    /// credential then comes from `pass_env`).
    pub login_volume: Option<String>,
    /// The private directory of the per-run env files.
    pub env_dir: PathBuf,
    /// The user's home, whose owner must own `env_dir`.
    pub home: PathBuf,
    /// Names of variables of this process to pass into the container (a provider credential).
    pub pass_env: Vec<String>,
}

impl DockerLauncher {
    /// A launcher with the default limits: 2 CPUs, 4 GiB, 512 processes, the default bridge.
    #[must_use]
    pub fn new(image: &str, env_dir: PathBuf, home: &Path) -> Self {
        Self {
            program: "docker".to_owned(),
            image: image.to_owned(),
            user: None,
            cpus: "2".to_owned(),
            memory: "4g".to_owned(),
            pids_limit: 512,
            network: "bridge".to_owned(),
            runtime: None,
            login_volume: Some("fogon-agent-login".to_owned()),
            env_dir,
            home: home.to_path_buf(),
            pass_env: Vec::new(),
        }
    }
}

/// What one launch asks of `docker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerPlan {
    /// The arguments of `docker` (without the program).
    pub args: Vec<String>,
    /// The container's name (`fogon-run-<run>`), which a stop signals.
    pub container: String,
    /// Where the env file goes.
    pub env_file: PathBuf,
    /// The env file's lines (names only in its `Debug`).
    pub env: RunEnv,
}

/// Keeps the characters of an id that are safe in a file and container name.
fn safe_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(64)
        .collect()
}

/// A workspace path `--mount` can carry: absolute, and nothing that splits its option list.
fn check_workspace(cwd: &Path) -> Result<String, String> {
    let text = cwd.display().to_string();
    if !cwd.is_absolute() {
        return Err(format!("the run directory {text} is not an absolute path"));
    }
    if text.contains([',', '\n', '\r', '\0']) || text.contains("docker.sock") {
        return Err(format!("the run directory {text} cannot be mounted safely"));
    }
    Ok(text)
}

impl DockerLauncher {
    /// The plan of one launch. `host_env` looks up a variable of `pass_env`. Pure: the caller
    /// does the I/O.
    ///
    /// # Errors
    /// A message when the run directory cannot be mounted safely or a value cannot go in an env
    /// file.
    pub fn plan(
        &self,
        invocation: &Invocation,
        host_env: &dyn Fn(&str) -> Option<String>,
        fallback_id: &str,
    ) -> Result<DockerPlan, String> {
        let workspace = check_workspace(&invocation.cwd)?;
        let run_id = Some(safe_id(
            invocation.env.get(RUN_ID_VAR).map_or("", String::as_str),
        ))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| safe_id(fallback_id));
        let container = format!("fogon-run-{run_id}");

        // The allowlist: the home, the launcher's `pass_env` and the run's own variables.
        let mut pairs: Vec<(String, String)> = vec![("HOME".to_owned(), HOME.to_owned())];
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
        let lines = merge_env_lines(None, &pairs).map_err(|e| e.to_string())?;
        let env_file = self.env_dir.join(format!("{run_id}.env"));

        let mut args = vec![
            "run".to_owned(),
            "--rm".to_owned(),
            "--init".to_owned(),
            "--name".to_owned(),
            container.clone(),
            "--label".to_owned(),
            format!("dev.fogon.run={run_id}"),
        ];
        args.extend(self.confinement());
        args.extend(self.mounts(&workspace));
        args.extend(["-w".to_owned(), workspace]);
        args.extend(["--env-file".to_owned(), env_file.display().to_string()]);
        if let Some(user) = &self.user {
            args.extend(["--user".to_owned(), user.clone()]);
        }
        if let Some(runtime) = &self.runtime {
            args.extend(["--runtime".to_owned(), runtime.clone()]);
        }
        if invocation.stdin.is_some() {
            args.push("-i".to_owned());
        }
        args.push(self.image.clone());
        args.push(invocation.program.clone());
        args.extend(invocation.args.iter().cloned());
        Ok(DockerPlan {
            args,
            container,
            env_file,
            env: RunEnv::from_lines(lines),
        })
    }
}

impl DockerLauncher {
    /// The flags that confine the container: read-only root, no capabilities, no new privileges,
    /// the limits, the network and the name of the host.
    fn confinement(&self) -> Vec<String> {
        let pair = |flag: &str, value: &str| [flag.to_owned(), value.to_owned()];
        let mut args = vec!["--read-only".to_owned()];
        args.extend(pair("--cap-drop", "ALL"));
        args.extend(pair("--security-opt", "no-new-privileges"));
        args.extend(pair("--pids-limit", &self.pids_limit.to_string()));
        args.extend(pair("--cpus", &self.cpus));
        args.extend(pair("--memory", &self.memory));
        args.extend(pair("--memory-swap", &self.memory));
        args.extend(pair("--network", &self.network));
        args.extend(pair("--add-host", &format!("{HOST_NAME}:host-gateway")));
        // A `tmpfs` of the agent's own user, so a configured `--user` can write its home.
        let owner = self
            .user
            .as_deref()
            .and_then(|user| user.split_once(':'))
            .map_or_else(String::new, |(uid, gid)| format!(",uid={uid},gid={gid}"));
        args.extend(pair("--tmpfs", "/tmp:rw,nosuid,size=2g"));
        args.extend(pair(
            "--tmpfs",
            &format!("{HOME}:rw,nosuid,mode=0700,size=1g{owner}"),
        ));
        args
    }

    /// The only two mounts: the provider's login volume and the ticket's workspace.
    fn mounts(&self, workspace: &str) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(volume) = &self.login_volume {
            args.extend([
                "--mount".to_owned(),
                format!("type=volume,src={volume},dst={LOGIN_DIR}"),
            ]);
        }
        args.extend([
            "--mount".to_owned(),
            format!("type=bind,src={workspace},dst={workspace}"),
        ]);
        args
    }
}

struct ContainerStop {
    program: String,
    container: String,
    local_pid: u32,
}

#[async_trait]
impl Stop for ContainerStop {
    async fn term(&self) {
        process::shell(
            &self.program,
            &["kill", "--signal", "TERM", &self.container],
        )
        .await;
    }

    async fn kill(&self) {
        process::shell(&self.program, &["kill", &self.container]).await;
        process::shell(&self.program, &["rm", "-f", &self.container]).await;
        // The local `docker run` ends with its container; make sure it does.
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

#[async_trait]
impl Launcher for DockerLauncher {
    async fn launch(&self, invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let plan = self
            .plan(
                invocation,
                &|name| std::env::var(name).ok(),
                &format!("p{}-{nanos}", std::process::id()),
            )
            .map_err(LaunchError)?;
        env_file::prepare_dir(&self.env_dir, &self.home).map_err(LaunchError)?;
        env_file::sweep(&self.env_dir, env_file::STALE_AFTER);
        let file: EnvFile =
            env_file::write(&plan.env_file, &plan.env.render()).map_err(LaunchError)?;
        // A container of the same run that a crashed runtime left behind would take the name.
        process::shell(&self.program, &["rm", "-f", &plan.container]).await;
        let mut command = Command::new(&self.program);
        command.args(&plan.args);
        // The client needs the user's docker configuration and daemon address, nothing else.
        command.env_clear();
        for name in [
            "PATH",
            "HOME",
            "DOCKER_HOST",
            "DOCKER_CONTEXT",
            "DOCKER_CONFIG",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let (program, container) = (self.program.clone(), plan.container.clone());
        // The env file lives as long as the process: the guard drops (and deletes it) at its end.
        process::spawn(
            command,
            invocation.stdin.clone(),
            move |local_pid| {
                Box::new(ContainerStop {
                    program,
                    container,
                    local_pid,
                })
            },
            Some(Box::new(file)),
        )
    }
}
