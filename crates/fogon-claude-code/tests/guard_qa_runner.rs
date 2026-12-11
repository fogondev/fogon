//! D53: the one `fogon` command an agent may run is the QA runner, by the entry `fogon qa run`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use fogon_core::factory::application::agent_policy;
use fogon_core::factory::domain::StackCommands;
use serde_json::json;

/// AC12: with the entry, `fogon qa run ...` passes and nothing else of `fogon` does.
#[test]
fn only_fogon_qa_run_is_allowed_for_a_project_agent() {
    let h = Harness::new();
    for command in [
        "fogon qa run x.yaml --repo . --commit abc --out .fogon/tmp/out",
        "fogon qa run",
        "fogon qa run a.yaml b.yaml --repo . --commit abc --out .fogon/reviews/K-qa/pass-1 --base ../qa-base --base-commit def",
    ] {
        h.bash_allowed("fogon", command);
    }
    for command in [
        "fogon",
        "fogon qa",
        "fogon qa other",
        "fogon qa runx",
        "fogon sync",
        "fogon permissions install",
        "fogon run qa",
        "/usr/local/bin/fogon qa run x.yaml",
        "./fogon qa run x.yaml",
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
        "fogon qa",
        "command not allowed for this agent: fogon",
    );
    h.bash_blocked(
        "fogon",
        "fogon qa other",
        "command not allowed for this agent: fogon",
    );
    h.bash_blocked(
        "fogon",
        "/usr/local/bin/fogon qa run x.yaml",
        "command path not allowed",
    );
}

/// The entry is checked on the command of each segment, not only on the first one.
#[test]
fn a_chained_fogon_command_is_checked_too() {
    let h = Harness::new();
    h.bash_blocked(
        "fogon",
        "fogon qa run x.yaml && fogon sync --apply x",
        "command not allowed for this agent: fogon",
    );
    h.bash_blocked(
        "fogon",
        "git status; fogon login",
        "command not allowed for this agent: fogon",
    );
}

/// Every project agent has the entry (it runs the QA of its project).
#[test]
fn every_project_agent_may_run_the_qa_runner() {
    let h = Harness::new();
    for station in common::STATIONS {
        h.bash_allowed(
            station,
            "fogon qa run x.yaml --repo . --commit abc --out .fogon/tmp/o",
        );
    }
}

/// AC13: a stack command list containing `fogon` is still refused, so the entry cannot be added
/// through the stack.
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
