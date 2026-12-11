//! `fogon-mcp skill-loaded`: the `PostToolUse` hook that records the skills an agent loads (D99).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use fogon_core::factory::domain::{RemoteId, StateScope};
use fogon_core::perspective::application::SkillStore;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};

const TASK: &str = "00000000-0000-4000-8000-000000000114";

/// A `PostToolUse` event as Claude Code sends it.
fn event(tool: &str, input: &Value) -> Value {
    json!({
        "session_id": "7e0f4f5a-4a0e-4c8b-9d36-0f2b1c0d2a11",
        "transcript_path": "/home/agent/.claude/projects/-work/7e0f.jsonl",
        "cwd": "/work/fogon",
        "permission_mode": "default",
        "hook_event_name": "PostToolUse",
        "tool_name": tool,
        "tool_input": input,
        "tool_response": {"success": true},
        "tool_use_id": "toolu_01ABC"
    })
}

fn hook(db: &Path, task: Option<&str>, event: &Value) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
    process
        .args(["skill-loaded", "--project", "fogon", "--state-db"])
        .arg(db)
        .env_remove("MULTICA_TASK_ENV_FILE")
        .env("MULTICA_SERVER_URL", "http://127.0.0.1:1")
        .env("MULTICA_TOKEN", "mul_placeholder_token")
        .env(
            "MULTICA_WORKSPACE_ID",
            "00000000-0000-4000-8000-000000000001",
        )
        .env("MULTICA_AGENT_ID", "00000000-0000-4000-8000-00000000000e")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match task {
        Some(task) => process.env("MULTICA_TASK_ID", task),
        None => process.env_remove("MULTICA_TASK_ID"),
    };
    let mut child = process.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// The skills of a chat that has the task `TASK`.
async fn skills_of_the_task(db: &Path) -> Vec<String> {
    let store = SqliteStateStore::open(db).await.unwrap();
    let scope = StateScope::new("s").unwrap();
    let chat = RemoteId::new("chat-1").unwrap();
    store
        .bind_chat_task(&scope, &chat, &RemoteId::new(TASK).unwrap())
        .await
        .unwrap();
    store.chat_skills(&scope, &chat).await.unwrap()
}

#[tokio::test]
async fn a_skill_tool_call_and_a_skill_file_read_are_recorded_for_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    for e in [
        event("Skill", &json!({"skill": "security"})),
        event(
            "Read",
            &json!({"file_path": "/home/agent/.claude/skills/architecture/SKILL.md"}),
        ),
        // Loaded twice, and tools that load nothing.
        event("Skill", &json!({"skill": "security"})),
        event("Bash", &json!({"command": "cargo test"})),
        event("Read", &json!({"file_path": "/work/fogon/README.md"})),
    ] {
        let out = hook(&db, Some(TASK), &e);
        assert_eq!(out.status.code(), Some(0));
        assert!(
            out.stdout.is_empty(),
            "the hook adds nothing to the context"
        );
    }
    let mut skills = skills_of_the_task(&db).await;
    skills.sort();
    assert_eq!(skills, ["architecture", "security"]);
}

#[tokio::test]
async fn a_hook_that_cannot_record_never_fails_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    // No task in the environment: nothing to tie the skill to.
    let out = hook(&db, None, &event("Skill", &json!({"skill": "security"})));
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(skills_of_the_task(&db).await, Vec::<String>::new());
    // A state database that cannot be opened.
    std::fs::write(dir.path().join("a-file"), "x").unwrap();
    let missing = dir.path().join("a-file/state.db");
    let out = hook(
        &missing,
        Some(TASK),
        &event("Skill", &json!({"skill": "qa"})),
    );
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stderr).contains("skill-loaded"));
}
