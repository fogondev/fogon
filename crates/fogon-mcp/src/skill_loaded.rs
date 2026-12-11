//! `fogon-mcp skill-loaded`: the `PostToolUse` hook that notes which skills the agent loads (D99).
//! A `Skill` tool call, or a read of a `SKILL.md`, records "skill X loaded" for the run in the state
//! database; `fogond` ties the run to its chat and the app lights up that perspective.
//!
//! It runs after every `Skill` and `Read` call, so it reads the event first and opens nothing
//! when the call loads no skill. It never fails the turn and adds nothing to the agent's context:
//! a problem is one line on stderr, and the exit code is always 0.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_brasa::{EnvRun, RunSource};
use fogon_claude_code::loaded_skill;
use fogon_core::perspective::application::SkillStore;
use fogon_core::perspective::domain::NewSkillLoad;
use fogon_sqlite::SqliteStateStore;

/// A hook event is a few kilobytes; anything near this is not one.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// Identity and location of one hook; they come from the command line, never from the event.
#[derive(Debug, clap::Args)]
pub(crate) struct SkillArgs {
    /// The project of the agent: fixed by the install, so a run cannot name another one's.
    #[arg(long)]
    pub(crate) project: String,
    /// The state database where the loads are kept; `fogon permissions install` sets it.
    #[arg(long)]
    pub(crate) state_db: PathBuf,
}

/// Reads the `PostToolUse` event on `stdin` and records the skill it loaded, if any.
pub(crate) fn run(args: &SkillArgs, stdin: &mut dyn Read) -> ExitCode {
    let mut event = String::new();
    let _ = stdin.take(MAX_EVENT_BYTES).read_to_string(&mut event);
    if let Some(skill) = loaded_skill(&event)
        && let Err(message) = record(args, &skill)
    {
        let _ = writeln!(std::io::stderr(), "fogon-mcp skill-loaded: {message}");
    }
    ExitCode::SUCCESS
}

fn record(args: &SkillArgs, skill: &str) -> Result<(), String> {
    let task = EnvRun.current()?.task_id;
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0);
    let load = NewSkillLoad {
        project: args.project.clone(),
        task: task.as_str().to_owned(),
        skill: skill.to_owned(),
        at,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| format!("runtime: {error}"))?;
    runtime.block_on(async {
        let store = SqliteStateStore::open(&args.state_db)
            .await
            .map_err(|error| format!("the state database cannot be opened ({error})"))?;
        store
            .record_skill_load(&load)
            .await
            .map_err(|error| format!("the load could not be kept ({error})"))
    })
}
