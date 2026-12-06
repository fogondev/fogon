//! Claude Code provider adapter: the `PreToolUse` guard that enforces each role's permissions.
//!
//! Driven adapter (D17). The guard (`fogon guard`) and the installer (`fogon permissions install`
//! and `check`) write and enforce each role's `policy.json`, `settings.json` and manifest, and
//! report drift. They replaced the Phase 1 scripts under `tools/roles/`, now removed.

#![forbid(unsafe_code)]

mod guard;
mod install;

pub use guard::{Verdict, run_guard};
pub use install::FsPermissionsInstaller;
