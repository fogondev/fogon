//! Claude Code provider adapter: the `PreToolUse` guard that enforces each role's permissions.
//!
//! Driven adapter (D17). The guard (`fogon guard`) and the installer (`fogon permissions install`
//! and `check`) write and enforce each role's `policy.json`, `settings.json` and manifest, and
//! report drift. They replaced the Phase 1 scripts under `tools/roles/`, now removed.

#![forbid(unsafe_code)]

mod container_install;
mod grader;
mod guard;
mod install;
mod provider;
mod skills;
mod turn_meter;

pub use container_install::{install_from_source, read_source};
pub use grader::{ClaudeCodeGrader, GRADER_DENIED_TOOLS};
pub use guard::{Verdict, evaluate_bash, run_guard, run_guard_with};
pub use install::{FsPermissionsInstaller, guard_hook_command};
pub use provider::{
    CONTAINER_CONFIG_DIR, ClaudeCodeProvider, ClaudeInstallRenderer, config_dir_of,
};
pub use skills::FsSkillInstaller;
pub use turn_meter::{MAX_TRANSCRIPT_BYTES, hook_output, transcript_path};
