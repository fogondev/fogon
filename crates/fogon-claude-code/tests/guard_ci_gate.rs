//! The mechanical `ci-gate` role (D76, AC30): the guard refuses every command and every write.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use serde_json::json;

#[test]
fn the_guard_refuses_every_command_for_the_ci_gate() {
    let harness = Harness::new();
    for command in [
        "gh pr checks 1",
        "git status",
        "multica issue get X",
        "fogon gate integration",
        "make test",
        "docker ps",
    ] {
        harness.bash_blocked("ci-gate", command, "not allowed for this role");
    }
}

#[test]
fn the_guard_refuses_every_write_for_the_ci_gate() {
    let harness = Harness::new();
    let path = harness.workdir.join("note.md");
    for tool in ["Write", "Edit"] {
        let verdict = harness.run(
            "ci-gate",
            tool,
            &json!({"file_path": path, "content": "x", "old_string": "a", "new_string": "b"}),
        );
        assert_ne!(verdict, fogon_claude_code::Verdict::Allow, "{tool}");
    }
}
