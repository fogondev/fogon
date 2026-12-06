//! Claude Code provider adapter: the `PreToolUse` guard that enforces each role's permissions.
//!
//! Driven adapter (D17). The guard replaces `tools/roles/guard.py`; the installer replaces
//! `tools/roles/build.rb` and `install.sh`: it writes each role's `policy.json`, `settings.json`
//! and a manifest, and reports drift.

#![forbid(unsafe_code)]

mod guard;
mod install;

pub use guard::{Verdict, run_guard};
pub use install::FsPermissionsInstaller;
