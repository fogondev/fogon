//! FOGO-70 (CISO F2): the memory repo lives under `~/.fogon`, which the guard protects, so no role
//! can approve or change memory through its own tools.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use std::path::Path;

use common::Harness;
use fogon_claude_code::{Verdict, run_guard};
use serde_json::{Value, json};

const CWD: &str = "/Users/fogon/developments/x";

fn verdict(role: &str, tool: &str, input: &Value) -> Verdict {
    let h = Harness::new();
    let event = json!({"tool_name": tool, "tool_input": input, "cwd": Path::new(CWD)});
    let stdin = event.to_string().into_bytes();
    run_guard(
        Some(&h.policy_path(role)),
        &mut stdin.as_slice(),
        Some(common::HOME),
    )
}

#[track_caller]
fn refused(tool: &str, input: &Value) {
    for role in ["architect", "developer", "ciso", "devops", "chief-of-staff"] {
        assert!(
            matches!(verdict(role, tool, input), Verdict::Block { .. }),
            "{role}: {tool} {input} should be refused"
        );
    }
}

#[test]
fn git_apply_in_the_memory_repo_is_refused() {
    refused(
        "Bash",
        &json!({"command": "git -C ~/.fogon/memory apply /tmp/x.patch"}),
    );
    refused(
        "Bash",
        &json!({"command": "git -C /Users/fogon/.fogon/memory apply /tmp/x.patch"}),
    );
}

#[test]
fn git_commit_through_a_relative_path_to_the_memory_repo_is_refused() {
    refused(
        "Bash",
        &json!({"command": "git -C ../../.fogon/memory commit -m x"}),
    );
    refused(
        "Bash",
        &json!({"command": "git -C ../../.fogon/memory commit --allow-empty -m approve"}),
    );
}

#[test]
fn writing_or_editing_memory_md_is_refused() {
    let path = "/Users/fogon/.fogon/memory/roles/developer/MEMORY.md";
    refused("Write", &json!({"file_path": path, "content": "x"}));
    refused(
        "Edit",
        &json!({"file_path": path, "old_string": "a", "new_string": "b"}),
    );
}

#[test]
fn reading_a_proposal_file_is_refused() {
    refused(
        "Read",
        &json!({"file_path": "/Users/fogon/.fogon/memory/proposals/p-1.md"}),
    );
}
