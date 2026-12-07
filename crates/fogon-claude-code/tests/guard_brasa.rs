//! Brasa's database is a person's (CISO C1 on FOGO-116): no role reads, writes or names it.
//! It lives under `~/.fogon/brasa/`, and `BRASA_DB` is refused like a credential.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use std::path::Path;

use common::Harness;
use fogon_claude_code::{Verdict, run_guard};
use serde_json::{Value, json};

const DEV: &str = "/Users/fogon/developments/x";

fn verdict(role: &str, tool: &str, input: &Value) -> Verdict {
    let h = Harness::new();
    let event = json!({"tool_name": tool, "tool_input": input, "cwd": Path::new(DEV)});
    let stdin = event.to_string().into_bytes();
    run_guard(
        Some(&h.policy_path(role)),
        &mut stdin.as_slice(),
        Some(common::HOME),
    )
}

#[track_caller]
fn refused(role: &str, command: &str) {
    match verdict(role, "Bash", &json!({"command": command})) {
        Verdict::Allow => panic!("{role}: {command} should be refused"),
        Verdict::Block { reason, .. } => {
            assert_eq!(reason, "reading credentials", "{role}: {command}");
        }
    }
}

#[test]
fn no_role_touches_the_memory_database_by_path() {
    for role in [
        "developer",
        "devops",
        "ciso",
        "architect",
        "qa",
        "chief-of-staff",
    ] {
        for command in [
            "cat ~/.fogon/brasa/memory.db",
            "cat $HOME/.fogon/brasa/memory.db-wal",
            "cp /Users/fogon/.fogon/brasa/memory.db memory-copy.db",
            "ls ~/.fogon/brasa",
        ] {
            refused(role, command);
        }
        for tool in ["Read", "Write", "Edit"] {
            let input = json!({"file_path": "/Users/fogon/.fogon/brasa/memory.db",
                               "content": "x", "old_string": "a", "new_string": "b"});
            let blocked = matches!(verdict(role, tool, &input), Verdict::Block { .. });
            assert!(blocked, "{role}: {tool}");
        }
    }
}

#[test]
fn no_role_names_the_database_variable() {
    for role in [
        "developer",
        "devops",
        "ciso",
        "architect",
        "qa",
        "chief-of-staff",
    ] {
        for command in [
            "echo $BRASA_DB",
            "printf '%s' \"${BRASA_DB}\"",
            "git log --grep BRASA_DB",
        ] {
            refused(role, command);
        }
    }
    refused("developer", "make import DB=$BRASA_DB");
}

#[test]
fn ordinary_brasa_work_stays_allowed() {
    for command in [
        "make test",
        "git diff crates/brasa/brasa-cli/src/commands.rs",
        "cat target/scratch/memory.db",
    ] {
        let allowed = verdict("developer", "Bash", &json!({"command": command}));
        assert_eq!(allowed, Verdict::Allow, "{command}");
    }
}

/// P5 (CISO on FOGO-116): Multica writes the turn's task and token to
/// `<tmp>/multica-claude-warm-<id>/task-env.json`, next to the agent's own temp directory
/// `<tmp>/multica-claude-warm-<id>/tmp`. No role can write it, or the run could claim another
/// issue's taint.
#[test]
fn no_role_writes_the_task_env_file() {
    let file = "/var/folders/ab/xyz/T/multica-claude-warm-123/task-env.json";
    for role in [
        "developer",
        "devops",
        "ciso",
        "architect",
        "qa",
        "chief-of-staff",
    ] {
        for (tool, input) in [
            ("Write", json!({"file_path": file, "content": "{}"})),
            (
                "Edit",
                json!({"file_path": file, "old_string": "a", "new_string": "b"}),
            ),
            ("Bash", json!({"command": format!("echo '{{}}' > {file}")})),
            ("Bash", json!({"command": format!("cp evil.json {file}")})),
            (
                "Bash",
                json!({"command": "echo '{}' > $TMPDIR/../task-env.json"}),
            ),
            (
                "Bash",
                json!({"command": "echo '{}' > $MULTICA_TASK_ENV_FILE"}),
            ),
            (
                "Bash",
                json!({"command": "cd .. && echo '{}' > task-env.json"}),
            ),
        ] {
            let blocked = matches!(verdict(role, tool, &input), Verdict::Block { .. });
            assert!(blocked, "{role}: {tool} {input}");
        }
    }
}
