//! A scripted stand-in for a provider CLI such as `claude` (D48).
//!
//! The script is a JSON file named by `FOGON_PROVIDER_EMULATOR_SCRIPT` (format version 1, see
//! spec FOGO-54, decision 9, in git history). Rules match on exact arguments and environment
//! conditions; the first match wins. The emulator never reads stdin, never opens the network and
//! never writes anywhere but the script's `log`. The log never holds the value of any variable
//! except `CLAUDE_CONFIG_DIR`. It is a dev and test tool: never a normal dependency, never shipped.

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

mod mcp;

/// Name of the variable that holds the script path.
pub const SCRIPT_VAR: &str = "FOGON_PROVIDER_EMULATOR_SCRIPT";
/// Exit code when no rule matches the invocation.
pub const EXIT_NO_RULE: u8 = 97;
/// Exit code when the script is missing or invalid.
pub const EXIT_BAD_SCRIPT: u8 = 98;
/// Longest allowed `sleep_ms`.
pub const MAX_SLEEP_MS: u64 = 60_000;

const CONFIG_DIR_VAR: &str = "CLAUDE_CONFIG_DIR";
const TOKEN_VAR: &str = "CLAUDE_CODE_OAUTH_TOKEN";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    version: u64,
    log: Option<String>,
    rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    /// The exact arguments; without it the rule matches whatever `args_contain` asks.
    args: Option<Vec<String>>,
    /// Arguments that must appear, in any position (`["--resume", "abc"]` needs both).
    #[serde(default)]
    args_contain: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, Condition>,
    sleep_ms: Option<u64>,
    /// Calls the emulated agent makes to the MCP server named by `--mcp-config`, in order,
    /// before it prints its stdout. Their results go to the log.
    #[serde(default)]
    mcp_calls: Vec<McpCall>,
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    stderr: String,
    exit: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct McpCall {
    tool: String,
    #[serde(default)]
    arguments: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    equals: Option<String>,
    suffix: Option<String>,
    unset: Option<bool>,
}

impl Condition {
    fn holds(&self, value: Option<&str>) -> bool {
        self.equals.as_deref().is_none_or(|e| value == Some(e))
            && self
                .suffix
                .as_deref()
                .is_none_or(|s| value.is_some_and(|v| v.ends_with(s)))
            && self.unset.is_none_or(|u| u == value.is_none())
    }
}

fn parse(text: &str) -> Result<Script, String> {
    let script: Script = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if script.version != 1 {
        return Err(format!(
            "unsupported version {}, expected 1",
            script.version
        ));
    }
    if script.log.as_deref().is_some_and(|l| !l.starts_with('/')) {
        return Err("log must be an absolute path".into());
    }
    for (i, rule) in script.rules.iter().enumerate() {
        if rule.sleep_ms.is_some_and(|ms| ms > MAX_SLEEP_MS) {
            return Err(format!("rule {i}: sleep_ms is above {MAX_SLEEP_MS}"));
        }
        if rule.args.is_none() && rule.args_contain.is_empty() {
            return Err(format!("rule {i}: needs args or args_contain"));
        }
        if rule.exit > 255 {
            return Err(format!("rule {i}: exit must be 0-255"));
        }
        for (name, cond) in &rule.env {
            if cond.equals.is_none() && cond.suffix.is_none() && cond.unset.is_none() {
                return Err(format!("rule {i}: empty condition for {name}"));
            }
        }
    }
    Ok(script)
}

fn bad(err: &mut dyn Write, reason: &str) -> u8 {
    let _ = writeln!(err, "fogon-provider-emulator: bad script: {reason}");
    EXIT_BAD_SCRIPT
}

/// Name of the script file looked up next to the invoked path when the variable is unset.
pub const SIBLING_SCRIPT: &str = "fogon-provider-emulator.json";

/// The script path: the variable, else `fogon-provider-emulator.json` in the directory of
/// `argv0` as given (not the resolved symlink target), only when `argv0` is absolute.
fn script_path(argv0: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(path) = env(SCRIPT_VAR) {
        return Some(path);
    }
    let path = std::path::Path::new(argv0);
    if !path.is_absolute() {
        return None;
    }
    let sibling = path.parent()?.join(SIBLING_SCRIPT);
    sibling
        .is_file()
        .then(|| sibling.to_string_lossy().into_owned())
}

/// The sorted names of the environment variables that belong to an orchestrator (`FOGON_*` and the
/// old `MULTICA_*`), so a test can see what reached the agent without the log holding a value.
fn orchestration_names() -> Vec<String> {
    let mut names: Vec<String> = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .filter(|name| name.starts_with("FOGON_") || name.starts_with("MULTICA_"))
        .collect();
    names.sort();
    names
}

/// Answers one invocation. `argv0` is the path it was invoked by and `env` looks up a variable;
/// the returned value is the exit code.
pub fn run(
    argv0: &str,
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let Some(path) = script_path(argv0, env) else {
        let _ = writeln!(
            err,
            "fogon-provider-emulator: {SCRIPT_VAR} is not set and no {SIBLING_SCRIPT} next to {argv0}"
        );
        return EXIT_BAD_SCRIPT;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => return bad(err, &format!("cannot read {path}: {}", e.kind())),
    };
    let script = match parse(&text) {
        Ok(script) => script,
        Err(reason) => return bad(err, &reason),
    };
    let found = script.rules.iter().position(|rule| {
        rule.args.as_ref().is_none_or(|exact| exact == args)
            && rule.args_contain.iter().all(|wanted| args.contains(wanted))
            && rule
                .env
                .iter()
                .all(|(name, cond)| cond.holds(env(name).as_deref()))
    });
    if let Some(log) = &script.log {
        let line = json!({
            "args": args,
            "config_dir": env(CONFIG_DIR_VAR),
            "oauth_token_set": env(TOKEN_VAR).is_some(),
            // The names (never the values) of the orchestration variables the agent got.
            "orchestration_env": orchestration_names(),
            "rule": found,
        });
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(file, "{line}");
        }
    }
    let Some(rule) = found.map(|i| &script.rules[i]) else {
        let shown = serde_json::to_string(args).unwrap_or_default();
        let _ = writeln!(err, "fogon-provider-emulator: no rule for {shown}");
        return EXIT_NO_RULE;
    };
    if let Some(ms) = rule.sleep_ms {
        std::thread::sleep(Duration::from_millis(ms));
    }
    if !rule.mcp_calls.is_empty() {
        let lines = mcp::call(args, &rule.mcp_calls);
        if let Some(log) = &script.log
            && let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
        {
            for line in lines {
                let _ = writeln!(file, "{line}");
            }
        }
    }
    let _ = out.write_all(rule.stdout.as_bytes());
    let _ = err.write_all(rule.stderr.as_bytes());
    let _ = out.flush();
    u8::try_from(rule.exit).unwrap_or(EXIT_BAD_SCRIPT)
}
