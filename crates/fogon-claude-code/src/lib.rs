//! Claude Code provider adapter: the `PreToolUse` guard that enforces each role's permissions.
//!
//! Driven adapter (D17). The guard replaces `tools/roles/guard.py`.

#![forbid(unsafe_code)]

mod guard;

pub use guard::{Verdict, run_guard};
