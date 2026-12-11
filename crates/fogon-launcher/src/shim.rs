//! The `claude` the Multica daemon starts (D82): the same command line, run inside the agent's
//! sandbox with `sbx exec`. Pure: the caller does the I/O.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::{SandboxConfig, is_station_name};

/// The agent's home inside a sandbox (the kit's user).
pub const GUEST_HOME: &str = "/home/agent";
/// Where `fogon sandbox up` installs the stations' settings inside a sandbox.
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
    /// The station whose sandbox runs the turn.
    pub station: String,
    /// The sandbox.
    pub sandbox: String,
    /// Arguments for `sbx` (without the program name).
    pub sbx_args: Vec<String>,
    /// The id the in-sandbox process records its pid under, for [`kill_args`].
    pub run_id: String,
    /// Where the run's environment file goes: `<env_dir>/<run_id>.env`.
    pub env_file: PathBuf,
    /// What the file holds. Its `Debug` shows names only.
    pub env: RunEnv,
}

/// The run's environment as the lines of an env file: the verbatim lines of `sandbox.env`, then
/// `NAME=value` pairs. Values never reach a `Debug` print or an error.
#[derive(Clone, PartialEq, Eq)]
pub struct RunEnv {
    lines: Vec<String>,
}

impl RunEnv {
    /// An env file made of these lines (see [`merge_env_lines`]).
    #[must_use]
    pub fn from_lines(lines: Vec<String>) -> Self {
        Self { lines }
    }

    /// The file's text, one `NAME=value` per line.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }

    /// The variable names, without values; comments and blank lines are skipped.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.lines
            .iter()
            .filter_map(|line| line_name(line))
            .collect()
    }
}

impl std::fmt::Debug for RunEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunEnv")
            .field("names", &self.names())
            .finish()
    }
}

/// The name of an env-file line: the text before the first `=`, none for blanks and comments.
fn line_name(line: &str) -> Option<&str> {
    let name = line.split('=').next().unwrap_or_default().trim();
    (!name.is_empty() && !name.starts_with('#')).then_some(name)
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

/// The station of a run: the `stations/<station>/claude` of `CLAUDE_CONFIG_DIR` when the agent has one,
/// else the agent's name (`MULTICA_AGENT_NAME`).
#[must_use]
pub fn station_of_run(config: &SandboxConfig, env: &BTreeMap<String, String>) -> Option<String> {
    if let Some(dir) = env.get("CLAUDE_CONFIG_DIR") {
        let parts: Vec<&str> = dir.trim_end_matches('/').rsplit('/').take(3).collect();
        if let [last, station, stations] = parts.as_slice()
            && *last == "claude"
            && *stations == "stations"
            && is_station_name(station)
        {
            return Some((*station).to_owned());
        }
    }
    env.get("MULTICA_AGENT_NAME")
        .and_then(|name| config.station_of_agent(name))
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
    /// The directory of the per-run env files.
    pub env_dir: &'a Path,
    /// The text of `sandbox.env`, read by the caller when it is a regular file.
    pub sandbox_env: Option<&'a str>,
}

/// The plan for one turn.
///
/// # Errors
/// [`ShimError`] when the run has no station, or its directory is outside the mounted workspaces.
pub fn plan(config: &SandboxConfig, run: &Run<'_>) -> Result<ExecPlan, ShimError> {
    let Run {
        env,
        args,
        cwd,
        pid,
        read_settings,
        env_dir,
        sandbox_env,
    } = *run;
    let station = station_of_run(config, env).ok_or_else(|| {
        ShimError("no station for this run: set CLAUDE_CONFIG_DIR=.../stations/<station>/claude or MULTICA_AGENT_NAME".to_owned())
    })?;
    if !cwd.starts_with(&config.workspaces) {
        return Err(ShimError(format!(
            "the run directory {} is outside {}, the only host path the sandboxes see: set `workspaces` in sandbox.yaml",
            cwd.display(),
            config.workspaces.display()
        )));
    }
    let sandbox = config.sandbox_name(&station);
    let run_id = run_id(env, pid);
    let mut sbx = vec![
        "exec".to_owned(),
        "-i".to_owned(),
        "-w".to_owned(),
        cwd.display().to_string(),
    ];
    let lines = run_env(config, env, &station, &run_id, sandbox_env)?;
    let env_file = env_dir.join(format!("{run_id}.env"));
    sbx.push("--env-file".to_owned());
    sbx.push(env_file.display().to_string());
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
    sbx.extend(claude_args(&station, args, read_settings));
    Ok(ExecPlan {
        station,
        sandbox,
        sbx_args: sbx,
        run_id,
        env_file,
        env: RunEnv { lines },
    })
}

/// The lines of the run's env file: `sandbox.env` (minus the names the run sets itself), the
/// forwarded variables, and the fixed ones.
fn run_env(
    config: &SandboxConfig,
    env: &BTreeMap<String, String>,
    station: &str,
    run_id: &str,
    sandbox_env: Option<&str>,
) -> Result<Vec<String>, ShimError> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (name, value) in env {
        let passed = (PASSED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
            || config.pass_env.contains(name))
            && name != "MULTICA_CLI_PATH";
        if passed {
            pairs.push((name.clone(), value.clone()));
        }
    }
    pairs.push((
        "CLAUDE_CONFIG_DIR".to_owned(),
        format!("{GUEST_FOGON}/stations/{station}/claude"),
    ));
    pairs.push(("MULTICA_CLI_PATH".to_owned(), GUEST_MULTICA.to_owned()));
    pairs.push((
        "FOGON_PREPARE_RUN_STAGING".to_owned(),
        config.workspaces.join(STAGING_DIR).display().to_string(),
    ));
    pairs.push(("FOGON_RUN_ID".to_owned(), run_id.to_owned()));
    merge_env_lines(sandbox_env, &pairs)
}

/// The lines of an env file: the verbatim lines of `sandbox.env` that no pair shadows, then
/// `NAME=value` for every pair.
///
/// # Errors
/// [`ShimError`] when a value has a line break, which an env file cannot carry.
pub fn merge_env_lines(
    sandbox_env: Option<&str>,
    pairs: &[(String, String)],
) -> Result<Vec<String>, ShimError> {
    let mut lines: Vec<String> = Vec::new();
    for line in sandbox_env.unwrap_or_default().lines() {
        let shadowed = line_name(line).is_some_and(|n| pairs.iter().any(|(own, _)| own == n));
        if !shadowed {
            lines.push(line.to_owned());
        }
    }
    for (name, value) in pairs {
        if value.contains(['\n', '\r', '\0']) {
            return Err(ShimError(format!(
                "the value of {name} has a line break; an env file cannot carry it"
            )));
        }
        lines.push(format!("{name}={value}"));
    }
    Ok(lines)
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

/// The command line for `claude` inside the sandbox: the agent's memory server (for its project) replaces the
/// daemon's `--mcp-config` (a host file), and a host `--settings` file goes inline. A station the
/// daemon gives no `--mcp-config` (the CI gate) has no `mcp.json` in its sandbox and gets none.
fn claude_args(
    station: &str,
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
        out.push(format!("{GUEST_FOGON}/stations/{station}/mcp.json"));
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
