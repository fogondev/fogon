//! D53: the one `fogon` command a role may run is the QA runner, by the entry `fogon qa run`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use fogon_core::factory::application::role_policy;
use fogon_core::factory::domain::{Role, RolePermissions, StackCommands};
use serde_json::json;

/// AC12: with the entry, `fogon qa run ...` passes and nothing else of `fogon` does.
#[test]
fn only_fogon_qa_run_is_allowed_for_qa() {
    let h = Harness::new();
    for command in [
        "fogon qa run x.yaml --repo . --commit abc --out .fogon/tmp/out",
        "fogon qa run",
        "fogon qa run a.yaml b.yaml --repo . --commit abc --out .fogon/reviews/K-qa/pass-1 --base ../qa-base --base-commit def",
    ] {
        h.bash_allowed("qa", command);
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
        h.bash_blocked("qa", command, "");
    }
    h.bash_blocked(
        "qa",
        "fogon sync",
        "command not allowed for this role: fogon",
    );
    h.bash_blocked("qa", "fogon qa", "command not allowed for this role: fogon");
    h.bash_blocked(
        "qa",
        "fogon qa other",
        "command not allowed for this role: fogon",
    );
    h.bash_blocked(
        "qa",
        "/usr/local/bin/fogon qa run x.yaml",
        "command path not allowed",
    );
}

/// The entry is checked on the command of each segment, not only on the first one.
#[test]
fn a_chained_fogon_command_is_checked_too() {
    let h = Harness::new();
    h.bash_blocked(
        "qa",
        "fogon qa run x.yaml && fogon sync --apply x",
        "command not allowed for this role: fogon",
    );
    h.bash_blocked(
        "qa",
        "git status; fogon login",
        "command not allowed for this role: fogon",
    );
}

/// AC12: without the entry, `fogon qa run` is refused: no other role has it.
#[test]
fn no_other_role_may_run_the_qa_runner() {
    let h = Harness::new();
    for role in ["chief-of-staff", "architect", "developer", "devops", "ciso"] {
        h.bash_blocked(
            role,
            "fogon qa run x.yaml --repo . --commit abc --out .fogon/tmp/o",
            "command not allowed for this role: fogon",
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
    let permissions = RolePermissions {
        read: vec![],
        write: vec![],
        deny_write: vec![],
        commands: vec!["git".to_owned()],
        multica: fogon_core::factory::domain::MulticaCommands::default(),
        stack_commands: true,
        network: false,
        git_scope: None,
        gh: None,
        turn_meter: false,
    };
    let policy = role_policy(Role::Developer, &permissions, &stack);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("policy.json");
    std::fs::write(
        &path,
        json!({
            "role": policy.role, "write": policy.write, "deny_write": policy.deny_write,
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
