//! Claude Code provider adapter: the `PreToolUse` guard that enforces each project agent's permissions,
//! and the driver that asks `claude` for a run's turn and reads its stream (D127).
//!
//! Driven adapter (D17). The guard (`fogon guard`) and the installer (`fogon permissions install`
//! and `check`) write and enforce each project agent's `policy.json`, `settings.json` and manifest, and
//! report drift.

#![forbid(unsafe_code)]

mod decoder;
mod driver;
mod guard;
mod install;
mod skill_load;
mod skills;
mod stop_hook;
mod stream;
mod turn_meter;

pub use decoder::ClaudeStreamDecoder;
pub use driver::{ClaudeCodeConfig, ClaudeCodeDriver, GuardConfig, PROVIDER};
pub use guard::{Verdict, evaluate_bash, run_guard};
pub use install::{
    FsPermissionsInstaller, agent_mcp_config, agent_policy_file, agent_settings,
    guard_hook_command, talk_policy_file,
};
pub use skill_load::loaded_skill;
pub use skills::FsSkillInstaller;
pub use stop_hook::{
    BEFORE_DONE_MAX_BLOCKS, ScriptResult, StopHookConfig, StopHookIo, StopVerdict, initial_state,
    run_stop_hook, stop_hook_command, with_stop_hook,
};
pub use turn_meter::{MAX_TRANSCRIPT_BYTES, hook_output, transcript_path};
