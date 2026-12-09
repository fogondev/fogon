//! The `claude` the Multica daemon starts (D82): the same command line, run inside the role's
//! sandbox with `sbx exec`. Pure: the caller does the I/O.

use std::collections::BTreeMap;
use std::path::Path;

use crate::config::{SandboxConfig, is_role_name};

/// The agent's home inside a sandbox (the kit's user).
pub const GUEST_HOME: &str = "/home/agent";
/// Where `fogon sandbox up` installs the roles' settings inside a sandbox.
pub const GUEST_FOGON: &str = "/home/agent/.fogon";

/// The Linux multica CLI of the template; the daemon's `MULTICA_CLI_PATH` names the host's.
pub const GUEST_MULTICA: &str = "/opt/fogon/bin/multica";

/// The directory, under the workspaces, where `fogon prepare-run` builds its clones: on the
/// run directory's mount, so the clone enters it with one `rename` (D70, D82).
pub const STAGING_DIR: &str = ".fogon-staging";

/// Variables a run always gets from the daemon, by prefix.
const PASSED_PREFIXES: [&str; 1] = ["MULTICA_"];

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecPlan {
    /// The role whose sandbox runs the turn.
    pub role: String,
    /// The sandbox.
    pub sandbox: String,
    /// Arguments for `sbx` (without the program name).
    pub sbx_args: Vec<String>,
    /// The id the in-sandbox process records its pid under, for [`kill_args`].
    pub run_id: String,
}

/// Why the shim cannot run the turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShimError(pub String);

impl std::fmt::Display for ShimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ShimError {}

/// The role of a run: the `roles/<role>/claude` of `CLAUDE_CONFIG_DIR` when the agent has one,
/// else the agent's name (`MULTICA_AGENT_NAME`).
#[must_use]
pub fn role_of_run(config: &SandboxConfig, env: &BTreeMap<String, String>) -> Option<String> {
    if let Some(dir) = env.get("CLAUDE_CONFIG_DIR") {
        let parts: Vec<&str> = dir.trim_end_matches('/').rsplit('/').take(3).collect();
        if let [last, role, roles] = parts.as_slice()
            && *last == "claude"
            && *roles == "roles"
            && is_role_name(role)
        {
            return Some((*role).to_owned());
        }
    }
    env.get("MULTICA_AGENT_NAME")
        .and_then(|name| config.role_of_agent(name))
}

/// One turn as the daemon started it.
pub struct Run<'a> {
    /// The shim's environment.
    pub env: &'a BTreeMap<String, String>,
    /// `claude`'s arguments.
    pub args: &'a [String],
    /// The run directory.
    pub cwd: &'a Path,
    /// The shim's pid, to tell runs of one task apart.
    pub pid: u32,
    /// The text of a host file passed with `--settings`, which the sandbox cannot see: it is
    /// passed inline instead.
    pub read_settings: &'a dyn Fn(&Path) -> Option<String>,
}

/// The plan for one turn.
///
/// # Errors
/// [`ShimError`] when the run has no role, or its directory is outside the mounted workspaces.
pub fn plan(config: &SandboxConfig, run: &Run<'_>) -> Result<ExecPlan, ShimError> {
    let Run {
        env,
        args,
        cwd,
        pid,
        read_settings,
    } = *run;
    let role = role_of_run(config, env).ok_or_else(|| {
        ShimError("no role for this run: set CLAUDE_CONFIG_DIR=.../roles/<role>/claude or MULTICA_AGENT_NAME".to_owned())
    })?;
    if !cwd.starts_with(&config.workspaces) {
        return Err(ShimError(format!(
            "the run directory {} is outside {}, the only host path the sandboxes see: set `workspaces` in sandbox.yaml",
            cwd.display(),
            config.workspaces.display()
        )));
    }
    let sandbox = config.sandbox_name(&role);
    let run_id = run_id(env, pid);
    let mut sbx = vec![
        "exec".to_owned(),
        "-i".to_owned(),
        "-w".to_owned(),
        cwd.display().to_string(),
    ];
    if config.env_file.is_file() {
        sbx.push("--env-file".to_owned());
        sbx.push(config.env_file.display().to_string());
    }
    for (name, value) in env {
        let passed = (PASSED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
            || config.pass_env.contains(name))
            && name != "MULTICA_CLI_PATH";
        if passed {
            sbx.push("-e".to_owned());
            sbx.push(format!("{name}={value}"));
        }
    }
    sbx.push("-e".to_owned());
    sbx.push(format!(
        "CLAUDE_CONFIG_DIR={GUEST_FOGON}/roles/{role}/claude"
    ));
    sbx.push("-e".to_owned());
    sbx.push(format!("MULTICA_CLI_PATH={GUEST_MULTICA}"));
    sbx.push("-e".to_owned());
    sbx.push(format!(
        "FOGON_PREPARE_RUN_STAGING={}",
        config.workspaces.join(STAGING_DIR).display()
    ));
    sbx.push("-e".to_owned());
    sbx.push(format!("FOGON_RUN_ID={run_id}"));
    sbx.push(sandbox.clone());
    // A session of its own, so a cancel ends claude and every tool it started; the pid file is
    // how `kill_args` finds it, because ending `sbx exec` does not end the process inside.
    sbx.extend(
        [
            "setsid",
            "-w",
            "sh",
            "-c",
            "echo $$ > \"/tmp/fogon-run-$FOGON_RUN_ID.pid\"; exec claude \"$@\"",
            "fogon-run",
        ]
        .map(str::to_owned),
    );
    sbx.extend(claude_args(&role, args, read_settings));
    Ok(ExecPlan {
        role,
        sandbox,
        sbx_args: sbx,
        run_id,
    })
}

/// The `sbx` arguments that end a run's process group inside its sandbox: TERM, then KILL after
/// `grace_secs`.
#[must_use]
pub fn kill_args(plan: &ExecPlan, grace_secs: u32) -> Vec<String> {
    let script = format!(
        "f=/tmp/fogon-run-{id}.pid; [ -f \"$f\" ] || exit 0; p=$(cat \"$f\"); \
         kill -TERM -- \"-$p\" 2>/dev/null; i=0; \
         while kill -0 -- \"-$p\" 2>/dev/null && [ $i -lt {grace_secs} ]; do sleep 1; i=$((i+1)); done; \
         kill -KILL -- \"-$p\" 2>/dev/null; rm -f \"$f\"",
        id = plan.run_id
    );
    vec![
        "exec".to_owned(),
        plan.sandbox.clone(),
        "sh".to_owned(),
        "-c".to_owned(),
        script,
    ]
}

/// The command line for `claude` inside the sandbox: the role's own memory server replaces the
/// daemon's `--mcp-config` (a host file), and a host `--settings` file goes inline. A role the
/// daemon gives no `--mcp-config` (the CI gate) has no `mcp.json` in its sandbox and gets none.
fn claude_args(
    role: &str,
    args: &[String],
    read_settings: &dyn Fn(&Path) -> Option<String>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut iter = args.iter();
    let mut mcp = false;
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--mcp-config" => {
                mcp = true;
                iter.next();
            }
            "--settings" => {
                if let Some(value) = iter.next() {
                    out.push(arg.clone());
                    let inline = (!value.trim_start().starts_with('{'))
                        .then(|| read_settings(Path::new(value)))
                        .flatten();
                    out.push(inline.unwrap_or_else(|| value.clone()));
                }
            }
            _ => out.push(arg.clone()),
        }
    }
    if mcp {
        out.push("--mcp-config".to_owned());
        out.push(format!("{GUEST_FOGON}/roles/{role}/mcp.json"));
    }
    out
}

fn run_id(env: &BTreeMap<String, String>, pid: u32) -> String {
    let task: String = env.get("MULTICA_TASK_ID").map_or_else(String::new, |task| {
        task.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(64)
            .collect()
    });
    if task.is_empty() {
        format!("p{pid}")
    } else {
        format!("{task}-{pid}")
    }
}
