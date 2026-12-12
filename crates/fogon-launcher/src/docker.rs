//! The `docker` launcher (D120, D125): the agent runs in a hardened container of its own, one per
//! run, for the servers where `sbx` has no KVM to use. The container runs as the image's non-root
//! user with every capability dropped, `no-new-privileges`, a read-only root (writable `tmpfs`
//! for `/tmp` and the home), CPU, memory and process limits, and no Docker socket. It sees two
//! mounts: the ticket's workspace and the project's own login volume (one per project, so a
//! compromised run cannot read or plant the login of another project).
//!
//! The run's environment travels in a private env file, never on a command line. The runtime's
//! tool gateway is reachable as `host.docker.internal` (`--add-host ...:host-gateway` makes the
//! name work on Linux too). The network is Docker's default bridge for now; an egress proxy (a
//! network of its own with an allow-list) is the follow-up, and `network` already names it.

use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use fogon_core::work::runtime::{Invocation, LaunchError, Launcher, McpStdio, Process};
use tokio::process::Command;

use crate::env_file::{self, EnvFile};
use crate::env_file::{RunEnv, merge_env_lines};
use crate::process::{self, Stop};
use crate::run_files;

/// The variable that names the run, inside the container too.
const RUN_ID_VAR: &str = "FOGON_RUN_ID";
/// The variable that names the project of the run: it picks the login volume.
const PROJECT_VAR: &str = "FOGON_PROJECT";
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
    /// The base name of the volumes of the provider's login, mounted at `~/.claude`: the volume
    /// of a project is `<base>-<project>`. `None` mounts none (the credential then comes from
    /// `pass_env`).
    pub login_volume: Option<String>,
    /// The runtime's name: labels its containers (`dev.fogon.runtime`) so [`Self::reap`] removes
    /// only the ones this runtime left behind on a shared engine.
    pub runtime_name: Option<String>,
    /// The runtime's workspace root: a run directory outside it is refused.
    pub workspace_root: Option<PathBuf>,
    /// The private directory of the per-run env files.
    pub env_dir: PathBuf,
    /// The user's home, whose owner must own `env_dir`.
    pub home: PathBuf,
    /// Names of variables of this process to pass into the container (a provider credential).
    pub pass_env: Vec<String>,
    /// The address `host.docker.internal` resolves to. `None`: `host-gateway`, which is the
    /// gateway of docker0 (not of a custom `network`); the runtime sets the address the gateway
    /// listens on (`--gateway-bind`, or the one found on the network) so both agree.
    pub host_address: Option<std::net::IpAddr>,
}

impl DockerLauncher {
    /// A launcher with the default limits: 2 CPUs, 4 GiB, 512 processes, the default bridge.
    #[must_use]
    pub fn new(image: &str, env_dir: PathBuf, home: &Path) -> Self {
        Self {
            program: crate::docker_program(),
            image: image.to_owned(),
            user: None,
            cpus: "2".to_owned(),
            memory: "4g".to_owned(),
            pids_limit: 512,
            network: "bridge".to_owned(),
            runtime: None,
            login_volume: Some("fogon-agent-login".to_owned()),
            runtime_name: None,
            workspace_root: None,
            env_dir,
            home: home.to_path_buf(),
            pass_env: Vec::new(),
            host_address: None,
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

/// The longest project id a login volume name carries.
const MAX_PROJECT_ID: usize = 64;

/// A project id as a volume-name part, one-to-one: ASCII letters, digits and `-` stay, every other
/// byte becomes `_` and two lowercase hex digits. Two different projects never share a volume
/// (`a/b` is `a_2fb`, `ab` stays `ab`), which stripping the other characters did not guarantee.
fn volume_id(raw: &str) -> Result<String, String> {
    let mut out = String::new();
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            out.push(char::from(byte));
        } else {
            out.push('_');
            for nibble in [byte >> 4, byte & 0xf] {
                out.push(char::from_digit(u32::from(nibble), 16).unwrap_or('0'));
            }
        }
    }
    if out.len() > MAX_PROJECT_ID {
        return Err(format!(
            "the project name is too long for a login volume ({} characters, at most {MAX_PROJECT_ID})",
            out.len()
        ));
    }
    Ok(out)
}

/// A workspace path `--mount` can carry: absolute, with no `..`, under `root` when there is one,
/// and nothing that splits its option list.
fn check_workspace(cwd: &Path, root: Option<&Path>) -> Result<String, String> {
    let text = cwd.display().to_string();
    if !cwd.is_absolute() {
        return Err(format!("the run directory {text} is not an absolute path"));
    }
    if text.contains([',', '\n', '\r', '\0']) || text.contains("docker.sock") {
        return Err(format!("the run directory {text} cannot be mounted safely"));
    }
    if cwd.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("the run directory {text} has a `..` component"));
    }
    let Some(root) = root else {
        return Ok(text);
    };
    // A directory that exists is judged, and mounted, by its real path: a link inside the root
    // that leads elsewhere would otherwise bind-mount that elsewhere into the container.
    if let Ok(real) = cwd.canonicalize() {
        let real_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if !real.starts_with(&real_root) {
            return Err(format!(
                "the run directory {text} leads outside the runtime's root {}",
                root.display()
            ));
        }
        return check_workspace(&real, None);
    }
    // The workspace may be reported through its canonical path (a link in the root's path).
    if !cwd.starts_with(root) && !root.canonicalize().is_ok_and(|real| cwd.starts_with(real)) {
        return Err(format!(
            "the run directory {text} is outside the runtime's root {}",
            root.display()
        ));
    }
    Ok(text)
}

/// A name that is safe in a `--mount` option list, a label and a volume name.
fn check_name(what: &str, value: &str) -> Result<(), String> {
    let mut chars = value.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if first_ok && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        Ok(())
    } else {
        Err(format!(
            "{what} {value:?} must be letters, digits, `_`, `.` or `-`, starting with a letter or digit"
        ))
    }
}

/// `--user` as the launcher accepts it: `UID` or `UID:GID`, digits only.
fn check_user(user: &str) -> Result<(), String> {
    let digits = |s: &str| !s.is_empty() && s.len() <= 10 && s.chars().all(|c| c.is_ascii_digit());
    let ok = match user.split_once(':') {
        Some((uid, gid)) => digits(uid) && digits(gid),
        None => digits(user),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "the docker user {user:?} must be UID or UID:GID (digits)"
        ))
    }
}

impl DockerLauncher {
    /// Checks what the operator configured: no value may split a `--mount` option list or a flag.
    ///
    /// # Errors
    /// A message naming the offending value.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(volume) = &self.login_volume {
            check_name("the login volume", volume)?;
        }
        if let Some(name) = &self.runtime_name {
            check_name("the runtime name", name)?;
        }
        if let Some(user) = &self.user {
            check_user(user)?;
        }
        Ok(())
    }

    /// Removes the containers of this runtime that an earlier crash left running (`docker run
    /// --rm` containers outlive their client). Only those labelled with this runtime's name: on
    /// a shared engine the containers of another runtime stay. Does nothing without a name.
    pub async fn reap(&self) {
        let Some(name) = &self.runtime_name else {
            return;
        };
        let Ok(listed) = Command::new(&self.program)
            .args([
                "ps",
                "-aq",
                "--filter",
                "label=dev.fogon.run",
                "--filter",
                &format!("label=dev.fogon.runtime={name}"),
            ])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .await
        else {
            return;
        };
        let ids: Vec<String> = String::from_utf8_lossy(&listed.stdout)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            return;
        }
        let mut args = vec!["rm", "-f"];
        args.extend(ids.iter().map(String::as_str));
        process::shell(&self.program, &args).await;
    }

    /// The project part of the login volume's name; none without a login volume.
    fn project_volume_id(&self, invocation: &Invocation) -> Result<Option<String>, String> {
        if self.login_volume.is_none() {
            return Ok(None);
        }
        let raw = invocation.env.get(PROJECT_VAR).map_or("", String::as_str);
        Ok(Some(volume_id(raw)?).filter(|p| !p.is_empty()))
    }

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
        self.validate()?;
        let workspace = check_workspace(&invocation.cwd, self.workspace_root.as_deref())?;
        let project = self.project_volume_id(invocation)?;
        if self.login_volume.is_some() && project.is_none() {
            return Err(format!(
                "the run names no project ({PROJECT_VAR}): no login volume"
            ));
        }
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
        let prologue = run_files::prologue(&invocation.files)?;
        pairs.extend(prologue.env.iter().cloned());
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
        if let Some(name) = &self.runtime_name {
            args.extend(["--label".to_owned(), format!("dev.fogon.runtime={name}")]);
        }
        args.extend(self.confinement());
        args.extend(self.mounts(&workspace, project.as_deref()));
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
        if !prologue.script.is_empty() {
            // The run's files are written inside the container first (see `run_files`); the
            // container is `--rm` with a tmpfs home, so they vanish with it.
            args.extend([
                "sh".to_owned(),
                "-c".to_owned(),
                format!("{}exec \"$@\"", prologue.script),
                "fogon-run".to_owned(),
            ]);
        }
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
        let host = self
            .host_address
            .map_or_else(|| "host-gateway".to_owned(), |ip| ip.to_string());
        args.extend(pair("--add-host", &format!("{HOST_NAME}:{host}")));
        // A `tmpfs` of the agent's own user, so a configured `--user` can write its home.
        let owner =
            self.user
                .as_deref()
                .map_or_else(String::new, |user| match user.split_once(':') {
                    Some((uid, gid)) => format!(",uid={uid},gid={gid}"),
                    None => format!(",uid={user}"),
                });
        args.extend(pair("--tmpfs", "/tmp:rw,nosuid,size=2g"));
        args.extend(pair(
            "--tmpfs",
            &format!("{HOME}:rw,nosuid,mode=0700,size=1g{owner}"),
        ));
        args
    }

    /// The only two mounts: the provider's login volume and the ticket's workspace.
    fn mounts(&self, workspace: &str, project: Option<&str>) -> Vec<String> {
        let mut args = Vec::new();
        if let (Some(base), Some(project)) = (&self.login_volume, project) {
            args.extend([
                "--mount".to_owned(),
                format!("type=volume,src={base}-{project},dst={LOGIN_DIR}"),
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
    fn mcp_stdio(&self) -> McpStdio {
        McpStdio::Run
    }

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
