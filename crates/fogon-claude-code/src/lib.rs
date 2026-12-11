//! Claude Code provider adapter: the `PreToolUse` guard that enforces each project agent's permissions.
//!
//! Driven adapter (D17). The guard (`fogon guard`) and the installer (`fogon permissions install`
//! and `check`) write and enforce each project agent's `policy.json`, `settings.json` and manifest, and
//! report drift.

#![forbid(unsafe_code)]

mod container_install;
mod grader;
mod guard;
mod install;
mod provider;
mod skill_load;
mod skills;
mod turn_meter;

pub use container_install::{install_from_source, read_source};
pub use grader::{ClaudeCodeGrader, GRADER_DENIED_TOOLS};
pub use guard::{Verdict, evaluate_bash, run_guard};
pub use install::{FsPermissionsInstaller, guard_hook_command};
pub use provider::{
    CONTAINER_CONFIG_DIR, ClaudeCodeProvider, ClaudeInstallRenderer, config_dir_of,
};
pub use skill_load::loaded_skill;
pub use skills::FsSkillInstaller;
pub use turn_meter::{MAX_TRANSCRIPT_BYTES, hook_output, transcript_path};
