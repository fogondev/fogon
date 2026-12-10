//! The `PreToolUse` guard: reads one tool call as JSON and allows or blocks it.
//!
//! Behavior parity with the retired `guard.py`, plus the stricter rules named in the spec of
//! FOGO-26. It fails closed: any error blocks.

mod arguments;
mod bash;
mod git_scope;
mod multica;
mod open;
mod paths;
mod policy;
mod protected;
mod shell;
mod workflow;

use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use fogon_core::workflow::application::MoveReader;
use serde_json::{Map, Value};

use self::paths::{Context, check_glob, check_read, check_write};
use self::policy::Policy;

/// How long the guard may take to decide before it blocks.
const DECISION_LIMIT: Duration = Duration::from_secs(5);

/// Largest event accepted on stdin, in bytes.
const MAX_EVENT_BYTES: u64 = 1024 * 1024;

/// Tools that touch neither the filesystem nor the network.
const FREE_TOOLS: [&str; 9] = [
    "TodoWrite",
    "Task",
    "Agent",
    "ExitPlanMode",
    "ToolSearch",
    "Skill",
    "BashOutput",
    "KillShell",
    "KillBash",
];

/// Why a tool call is blocked: one line of text.
#[derive(Debug)]
pub(crate) struct Blocked(String);

impl Blocked {
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

pub(crate) type Check = Result<(), Blocked>;

/// The decision of the guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The tool call may run.
    Allow,
    /// The tool call is blocked.
    Block {
        /// The role of the policy, or `?` when it could not be read.
        role: String,
        /// Why.
        reason: String,
    },
}

impl Verdict {
    /// The exit code of the hook: 0 allows, 2 blocks.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Block { .. } => 2,
        }
    }

    /// The single line for stderr, when blocked. Control characters are replaced so it stays one line.
    #[must_use]
    pub fn message(&self) -> Option<String> {
        match self {
            Self::Allow => None,
            Self::Block { role, reason } => {
                let line = format!("fogon policy ({role}): {reason}");
                Some(line.replace(char::is_control, "?"))
            }
        }
    }

    fn block(role: &str, reason: Blocked) -> Self {
        Self::Block {
            role: role.to_owned(),
            reason: reason.0,
        }
    }
}

/// Decides one tool call: the policy at `policy_path`, the event read from `stdin`, and the
/// user's `home` (for `~`).
///
/// It always answers within five seconds: a file system call that never returns (a network
/// or automounted location) must not turn into a hook timeout, which Claude Code treats as
/// "allow". Past the limit the answer is a block.
#[must_use]
pub fn run_guard(policy_path: Option<&Path>, stdin: &mut dyn Read, home: Option<&str>) -> Verdict {
    run_guard_with(policy_path, stdin, home, None)
}

/// Like [`run_guard`], with the reader the workflow rule reads an issue with (FOGO-173). A policy
/// with a `workflow` block and no reader refuses every status move.
#[must_use]
pub fn run_guard_with(
    policy_path: Option<&Path>,
    stdin: &mut dyn Read,
    home: Option<&str>,
    reader: Option<Arc<dyn MoveReader>>,
) -> Verdict {
    let policy_path = policy_path.map(Path::to_path_buf);
    decide_with(
        move || policy::load(policy_path.as_deref()),
        stdin,
        home,
        reader,
    )
}

/// Decides one `Bash` command against a policy given as the bytes of its `policy.json`, exactly
/// as the hook would, without a file or a process: `fogond` uses it to check that a refusal an
/// agent reported is one the station's policy really gives (D59, approval cards). The decision
/// is the guard's own: same parser, same rules, same time limit.
#[must_use]
pub fn evaluate_bash(policy_json: &[u8], command: &str, cwd: &Path, home: Option<&str>) -> Verdict {
    let event = serde_json::json!({
        "tool_name": "Bash",
        "tool_input": {"command": command},
        "cwd": cwd,
    })
    .to_string();
    let policy_json = policy_json.to_vec();
    decide_with(
        move || policy::parse(&policy_json),
        &mut event.as_bytes(),
        home,
        None,
    )
}

fn decide_with(
    load: impl FnOnce() -> Result<Policy, Blocked> + Send + 'static,
    stdin: &mut dyn Read,
    home: Option<&str>,
    reader: Option<Arc<dyn MoveReader>>,
) -> Verdict {
    let mut bytes = Vec::new();
    let read = stdin
        .take(MAX_EVENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map(|_| bytes);
    let home = home.map(str::to_owned);
    within(DECISION_LIMIT, move || {
        let run = AssertUnwindSafe(|| {
            let policy = match load() {
                Ok(policy) => policy,
                Err(blocked) => return Verdict::block("?", blocked),
            };
            match event_and_decide(&policy, read, home.as_deref(), reader) {
                Ok(()) => Verdict::Allow,
                Err(blocked) => Verdict::block(&policy.role, blocked),
            }
        });
        catch_unwind(run).unwrap_or_else(|_| Verdict::block("?", Blocked::new("internal error")))
    })
}

/// Runs `decide` on its own thread and waits at most `limit` for the verdict. A thread that
/// does not finish is left behind: the process exits right after answering.
fn within(limit: Duration, decide: impl FnOnce() -> Verdict + Send + 'static) -> Verdict {
    let (sender, receiver) = mpsc::channel();
    let spawned = thread::Builder::new().spawn(move || {
        // The receiver is gone when the limit passed: nobody is waiting for this answer.
        let _ = sender.send(decide());
    });
    if spawned.is_err() {
        return Verdict::block("?", Blocked::new("internal error"));
    }
    match receiver.recv_timeout(limit) {
        Ok(verdict) => verdict,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Verdict::block("?", Blocked::new("the guard could not decide in time"))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Verdict::block("?", Blocked::new("internal error"))
        }
    }
}

fn malformed() -> Blocked {
    Blocked::new("malformed event")
}

/// A string field of the tool input; absent or null is the empty string, any other type is an error.
fn text<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, Blocked> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(""),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(malformed()),
    }
}

fn event_and_decide(
    policy: &Policy,
    bytes: std::io::Result<Vec<u8>>,
    home: Option<&str>,
    reader: Option<Arc<dyn MoveReader>>,
) -> Check {
    let bytes = bytes.map_err(|_| malformed())?;
    if bytes.len() as u64 > MAX_EVENT_BYTES {
        return Err(malformed());
    }
    let Ok(Value::Object(event)) = serde_json::from_slice(&bytes) else {
        return Err(malformed());
    };
    let tool = text(&event, "tool_name")?;
    let cwd = PathBuf::from(text(&event, "cwd")?);
    if !cwd.is_absolute() {
        return Err(malformed());
    }
    let empty = Map::new();
    let input = match event.get("tool_input") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(input)) => input,
        Some(_) => return Err(malformed()),
    };
    let ctx = Context {
        cwd,
        home: home.filter(|home| home.starts_with('/')).map(str::to_owned),
        reader,
    };
    decide(tool, input, policy, &ctx)
}

fn first<'a>(input: &'a Map<String, Value>, keys: [&str; 2]) -> Result<&'a str, Blocked> {
    let (a, b) = (text(input, keys[0])?, text(input, keys[1])?);
    Ok(if a.is_empty() { b } else { a })
}

fn decide(tool: &str, input: &Map<String, Value>, policy: &Policy, ctx: &Context) -> Check {
    if FREE_TOOLS.contains(&tool) || tool.starts_with("mcp__") {
        return Ok(());
    }
    match tool {
        "Bash" => bash::check_bash(text(input, "command")?, policy, ctx),
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            check_write(first(input, ["file_path", "notebook_path"])?, policy, ctx)
        }
        "Read" | "Grep" | "Glob" | "LS" => {
            let rules = bash::rules()?;
            let path = first(input, ["file_path", "path"])?;
            check_read(path, ctx, rules)?;
            if tool == "Glob" {
                check_glob(text(input, "pattern")?, path, ctx, rules)?;
            }
            Ok(())
        }
        "WebFetch" | "WebSearch" if policy.network => Ok(()),
        "WebFetch" | "WebSearch" => Err(Blocked::new("network not allowed for this role")),
        other => Err(Blocked::new(format!("tool not allowed: {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_that_never_returns_blocks_in_time() {
        let started = std::time::Instant::now();
        let verdict = within(Duration::from_millis(50), || {
            thread::sleep(Duration::from_secs(30));
            Verdict::Allow
        });
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            verdict.message().as_deref(),
            Some("fogon policy (?): the guard could not decide in time")
        );
        assert_eq!(verdict.exit_code(), 2);
    }

    #[test]
    fn a_decision_in_time_is_returned_and_a_panic_blocks() {
        assert_eq!(
            within(Duration::from_secs(5), || Verdict::Allow),
            Verdict::Allow
        );
        let panicked = within(Duration::from_secs(5), || panic!("boom"));
        assert_eq!(panicked.exit_code(), 2);
    }
}
