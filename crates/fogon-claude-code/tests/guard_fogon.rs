//! An agent runs no `fogon` command, and a stack command list cannot add one.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use fogon_core::factory::application::agent_policy;
use fogon_core::factory::domain::StackCommands;
use serde_json::json;

/// No `fogon` command passes for a project agent, whatever its arguments.
#[test]
fn no_fogon_command_is_allowed_for_a_project_agent() {
    let h = Harness::new();
    for command in [
        "fogon",
        "fogon qa",
        "fogon qa run x.yaml",
        "fogon sync",
        "fogon permissions install",
        "fogon run qa",
        "/usr/local/bin/fogon sync",
        "./fogon sync",
    ] {
        h.bash_blocked("fogon", command, "");
    }
    h.bash_blocked(
        "fogon",
        "fogon sync",
        "command not allowed for this agent: fogon",
    );
    h.bash_blocked(
        "fogon",
        "/usr/local/bin/fogon sync",
        "command path not allowed",
    );
}

/// The command is checked on each segment, not only on the first one.
#[test]
fn a_chained_fogon_command_is_checked_too() {
    let h = Harness::new();
    h.bash_blocked(
        "fogon",
        "git status && fogon sync --apply x",
        "command not allowed for this agent: fogon",
    );
    h.bash_blocked(
        "fogon",
        "git status; fogon login",
        "command not allowed for this agent: fogon",
    );
}

/// A stack command list containing `fogon` is refused.
#[test]
fn a_stack_command_list_with_fogon_is_refused() {
    assert!(StackCommands::parse("cargo,fogon").is_err());
    // And a policy with `fogon` as a plain stack command does not allow `fogon sync`.
    let stack = StackCommands::new(vec!["fogon".to_owned()]);
    let mut policy = agent_policy("fogon", &stack);
    policy.commands = vec!["git".to_owned(), "fogon".to_owned()];
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("policy.json");
    std::fs::write(
        &path,
        json!({
            "station": policy.station, "write": policy.write, "deny_write": policy.deny_write,
            "commands": policy.commands, "multica": policy.multica, "network": policy.network,
        })
        .to_string(),
    )
    .unwrap();
    let event =
        json!({"tool_name": "Bash", "tool_input": {"command": "fogon sync"}, "cwd": tmp.path()});
    let stdin = event.to_string().into_bytes();
    let verdict =
        fogon_claude_code::run_guard(Some(&path), &mut stdin.as_slice(), Some(common::HOME));
    assert!(matches!(verdict, fogon_claude_code::Verdict::Block { .. }));
}
