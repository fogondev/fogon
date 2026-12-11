//! Claude Code provider adapter: the `PreToolUse` guard that enforces each project agent's permissions.
//!
//! Driven adapter (D17). The guard (`fogon guard`) and the installer (`fogon permissions install`
//! and `check`) write and enforce each project agent's `policy.json`, `settings.json` and manifest, and
//! report drift.

#![forbid(unsafe_code)]

mod guard;
mod install;
mod skill_load;
mod skills;
mod stream;
mod turn_meter;

pub use guard::{Verdict, evaluate_bash, run_guard};
pub use install::{FsPermissionsInstaller, guard_hook_command};
pub use skill_load::loaded_skill;
pub use skills::FsSkillInstaller;
pub use turn_meter::{MAX_TRANSCRIPT_BYTES, hook_output, transcript_path};
