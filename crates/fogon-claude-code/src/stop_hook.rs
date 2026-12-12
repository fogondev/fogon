//! `before_done` (S8, T4.2): the `Stop` hook of a run. Claude Code runs it when the agent tries to
//! finish. The hook runs the scripts of the platform's guardrails in the run's directory:
//!
//! * all pass: it tells the runtime's gateway (`passed`) and lets the agent stop. The first time,
//!   when the agent has not delivered yet, it sends the agent back once to call `deliver_result`:
//!   the gateway refuses delivery until the scripts pass, so this is the first moment it can.
//! * one fails: it tells the gateway (`failed`, with the output) and blocks the stop with the
//!   output, so the agent fixes it and tries again. After [`BEFORE_DONE_MAX_BLOCKS`] blocks in a
//!   row it lets the agent stop: the gateway still holds `failed`, so the run cannot deliver and
//!   ends `before_done_failed`.
//!
//! The contract with Claude Code is its documented `Stop` hook: exit code 2 blocks the stop and
//! feeds stderr to the agent; exit code 0 lets it stop. A hook that cannot work at all (its
//! configuration is missing) exits 0 and reports nothing: the gateway then holds `pending`, which
//! also ends the run `before_done_failed`, so every failure of the hook fails closed at the runtime
//! without a loop in the agent.
//!
//! This crate spawns no process and opens no socket: the real scripts and the HTTP report are a
//! [`StopHookIo`] that the `fogon` binary provides.
//!
//! The configuration (scripts, gateway, secret, bound) and the counter live in two files of the
//! run's private directory whose names carry the token the guard refuses to read or write
//! (`fogon-run-policy-`): the agent cannot edit the scripts, read the secret or reset the counter.

use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// How many times in a row the hook blocks a stop before it lets the agent go.
pub const BEFORE_DONE_MAX_BLOCKS: u32 = 5;
/// The most output the hook sends back to the agent or the gateway, in bytes (the end of it).
const MAX_OUTPUT_BYTES: usize = 4_000;
/// The most of the hook's input read.
const MAX_STDIN_BYTES: u64 = 1024 * 1024;
/// The `timeout` of the hook in the settings, in seconds: scripts such as a test suite take time.
const HOOK_TIMEOUT_SECONDS: u32 = 900;

/// What the hook reads from its file: the platform's scripts and how to report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopHookConfig {
    /// The run, as the gateway names it.
    pub run: String,
    /// The gateway, as the agent's machine reaches it (`http://host:port`).
    pub gateway_url: String,
    /// The run's secret.
    pub secret: String,
    /// The scripts, in order, one line each.
    pub scripts: Vec<String>,
    /// Blocks in a row before the hook lets the agent stop.
    pub max_blocks: u32,
    /// The file that keeps the counter.
    pub state_path: String,
}

/// The counter of the hook, between two runs of it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    blocks: u32,
    #[serde(default)]
    nudged: bool,
}

/// The content of the counter file of a run that has not blocked yet.
#[must_use]
pub fn initial_state() -> String {
    serde_json::to_string(&State::default()).unwrap_or_default()
}

/// What one script did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptResult {
    /// It exited 0.
    pub passed: bool,
    /// What it printed on both outputs, the end of it.
    pub output: String,
}

/// What the hook touches outside itself, so tests play it.
pub trait StopHookIo {
    /// Runs one script in `cwd`.
    fn run_script(&self, script: &str, cwd: &Path) -> ScriptResult;

    /// Tells the gateway the scripts are running again, so a pass that came before does not
    /// stand if this run of them never ends (the hook is killed, times out or crashes).
    ///
    /// # Errors
    /// A message when the gateway cannot be reached or does not answer well.
    fn running(&self, config: &StopHookConfig) -> Result<(), String>;

    /// Tells the gateway what the scripts said; whether the run has delivered already.
    ///
    /// # Errors
    /// A message when the gateway cannot be reached or does not answer well.
    fn report(&self, config: &StopHookConfig, passed: bool, output: &str) -> Result<bool, String>;
}

/// What the hook decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopVerdict {
    /// Let the agent stop.
    Allow,
    /// Block the stop and tell the agent this.
    Block(String),
}

impl StopVerdict {
    /// The process exit code Claude Code reads: 2 blocks, 0 lets the agent stop.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Block(_) => 2,
        }
    }

    /// What goes to stderr, which Claude Code gives the agent on a block.
    #[must_use]
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Allow => None,
            Self::Block(text) => Some(text),
        }
    }
}

fn tail(text: &str, max: usize) -> String {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

/// The working directory the hook input names (`cwd`), else the process's.
fn cwd_of(input: &str) -> std::path::PathBuf {
    serde_json::from_str::<serde_json::Value>(input)
        .ok()
        .and_then(|value| value.get("cwd")?.as_str().map(std::path::PathBuf::from))
        .filter(|dir| dir.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn read_state(path: &str) -> State {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_state(path: &str, state: &State) {
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(path) {
        let _ = file.write_all(serde_json::to_string(state).unwrap_or_default().as_bytes());
    }
}

/// Decides one stop of the agent.
pub fn run_stop_hook(config_path: &Path, stdin: &mut dyn Read, io: &dyn StopHookIo) -> StopVerdict {
    let Some(config) = std::fs::read_to_string(config_path)
        .ok()
        .and_then(|text| serde_json::from_str::<StopHookConfig>(&text).ok())
    else {
        // Nothing to run and nothing reported: the gateway holds `pending`, the run cannot
        // deliver and ends `before_done_failed`. Blocking would only loop the agent.
        return StopVerdict::Allow;
    };
    let mut input = String::new();
    let _ = stdin.take(MAX_STDIN_BYTES).read_to_string(&mut input);
    let cwd = cwd_of(&input);
    let mut state = read_state(&config.state_path);
    // Before anything runs: an earlier pass must not stand if this run of the scripts never ends.
    let _ = io.running(&config);
    for script in &config.scripts {
        let result = io.run_script(script, &cwd);
        if result.passed {
            continue;
        }
        let output = tail(&result.output, MAX_OUTPUT_BYTES);
        let _ = io.report(&config, false, &output);
        if state.blocks >= config.max_blocks {
            // Gave up: the gateway keeps `failed`, so the run cannot deliver.
            return StopVerdict::Allow;
        }
        state.blocks += 1;
        write_state(&config.state_path, &state);
        return StopVerdict::Block(format!(
            "before_done failed: `{script}` did not pass (stop {} of {}). Fix what it reports, then finish again.\n\n{output}",
            state.blocks, config.max_blocks
        ));
    }
    state.blocks = 0;
    let delivered = io.report(&config, true, "");
    let nudge = matches!(delivered, Ok(false)) && !state.nudged;
    state.nudged |= nudge;
    write_state(&config.state_path, &state);
    if nudge {
        return StopVerdict::Block(
            "before_done passed. Report how this turn ends with deliver_result (and link_pr for each pull request you opened), then finish."
                .to_owned(),
        );
    }
    StopVerdict::Allow
}

/// The command Claude Code runs on `Stop`: the same program as the guard, over the run's file.
#[must_use]
pub fn stop_hook_command(program: &str, config_path: &str) -> String {
    let program = format!("'{}'", program.replace('\'', "'\\''"));
    let config = format!("'{}'", config_path.replace('\'', "'\\''"));
    format!("exec {program} hook stop --config {config}")
}

/// `settings` (the JSON a run passes with `--settings`) with a `Stop` hook that runs `command`.
/// `None` when `settings` is not a JSON object.
#[must_use]
pub fn with_stop_hook(settings: &str, command: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(settings).ok()?;
    let hooks = value
        .as_object_mut()?
        .entry("hooks")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()?;
    hooks.insert(
        "Stop".to_owned(),
        serde_json::json!([{
            "hooks": [{"type": "command", "command": command, "timeout": HOOK_TIMEOUT_SECONDS}],
        }]),
    );
    serde_json::to_string_pretty(&value).ok()
}
