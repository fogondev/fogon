//! `AC28b`: `fogon stats --json` prints the same bytes as when the CLI built the document itself.
//!
//! The state is seeded straight through the store and the report is read with `--no-collect`, so
//! no network is involved. A missing golden file is recorded and fails the test: it is created
//! once, from the code that built the document, and compared byte for byte ever after.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic
#![allow(clippy::too_many_arguments)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_core::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{
    Conversation, IssueBatch, IssueKey, IssueTitle, ModelId, ProviderName, RemoteIssue, RemoteRun,
    RunStatus, StatusChange, StatusKey, StoredRun, TokenCounts, UsageLine,
};
use fogon_sqlite::SqliteStateStore;

const URL: &str = "http://127.0.0.1:9";
const WORKSPACE: &str = "fogondev";
const ROLES: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];
const DEC_1: i64 = 1_796_083_200_000;
const HOUR: i64 = 3_600_000;

fn remote(value: &str) -> RemoteId {
    RemoteId::new(value).unwrap()
}

fn config() -> String {
    let mut text = String::from(
        "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nmemory:\n  repo: https://github.com/fogondev/brigade-memory\nagents:\n",
    );
    for role in ROLES {
        let _ = write!(
            text,
            "  - name: {role}\n    role: {role}\n    provider: claude-code\n    runtime: local\n"
        );
    }
    text.push_str("projects:\n  - name: fogon\n    integration_gate: devops\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\n    team:\n");
    for role in ROLES {
        let _ = writeln!(text, "      - {role}");
    }
    text.push_str("human:\n  language: es\n");
    text
}

fn run(id: &str, key: &str, role: Option<Role>, day: i64, input: u64, model: &str) -> StoredRun {
    let at = Timestamp(DEC_1 + day * 24 * HOUR + 10 * HOUR);
    StoredRun {
        issue_key: IssueKey::new(key).unwrap(),
        role,
        run: RemoteRun {
            id: remote(id),
            issue: remote(&format!("issue-{key}")),
            agent: role.map(|_| remote("agent-1")),
            status: RunStatus::new("completed").unwrap(),
            created_at: at,
            started_at: Some(at),
            completed_at: Some(Timestamp(at.0 + HOUR)),
            usage: vec![UsageLine {
                provider: ProviderName::new("claude").unwrap(),
                model: ModelId::new(model).unwrap(),
                tokens: TokenCounts {
                    input,
                    output: 2,
                    cache_read: 3,
                    cache_write: 4,
                },
            }],
        },
    }
}

fn change(id: &str, day: i64, hour: i64, from: &str, to: &str) -> StatusChange {
    StatusChange {
        id: remote(id),
        at: Timestamp(DEC_1 + day * 24 * HOUR + hour * HOUR),
        from: StatusKey::new(from).unwrap(),
        to: StatusKey::new(to).unwrap(),
    }
}

fn batch(key: &str, status: &str, runs: Vec<StoredRun>, changes: Vec<StatusChange>) -> IssueBatch {
    let updated = Timestamp(DEC_1 + 5 * 24 * HOUR);
    IssueBatch {
        project: remote("project-1"),
        issue: RemoteIssue {
            id: remote(&format!("issue-{key}")),
            key: IssueKey::new(key).unwrap(),
            status: StatusKey::new(status).unwrap(),
            updated_at: updated,
            last_activity_at: updated,
            title: Some(IssueTitle::new("A title")),
            created_at: None,
        },
        runs,
        changes,
        timeline_truncated: key == "FOGO-2",
        conversation: Conversation::default(),
        run_messages: vec![],
        collected_at: updated,
    }
}

async fn seed(path: &Path) {
    let store = SqliteStateStore::open(path).await.unwrap();
    let scope = StateScope::new(format!("multica:127.0.0.1:9/{WORKSPACE}")).unwrap();
    let first = vec![
        run(
            "r1",
            "FOGO-1",
            Some(Role::Developer),
            2,
            100,
            "claude-sonnet-5-5",
        ),
        run("r2", "FOGO-1", None, 3, 200, "claude-sonnet-5-5"),
        run(
            "r3",
            "FOGO-1",
            Some(Role::Architect),
            3,
            50,
            "mystery-model",
        ),
    ];
    let first_changes = vec![
        change("a1", 2, 8, "todo", "spec_ready"),
        change("a2", 2, 12, "spec_ready", "design_review"),
        change("a3", 2, 14, "design_review", "spec_ready"),
        change("a4", 3, 9, "spec_ready", "in_dev"),
    ];
    let second = vec![run(
        "r4",
        "FOGO-2",
        Some(Role::Developer),
        4,
        300,
        "claude-sonnet-5-5",
    )];
    let second_changes = vec![
        change("b1", 4, 8, "security_review", "ready_for_human"),
        change("b2", 4, 12, "ready_for_human", "done"),
    ];
    for batch in [
        batch("FOGO-1", "in_dev", first, first_changes),
        batch("FOGO-2", "done", second, second_changes),
    ] {
        store.store_issue(&scope, batch).await.unwrap();
    }
}

fn stats(dir: &Path, config: &Path, state: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .current_dir(dir)
        .args(["stats", "--no-collect", "--json"])
        // An `until` in the past: open stages end there, not at the wall clock.
        .args(["--since", "2026-12-01", "--until", "2026-12-07"])
        .args(["--config", config.to_str().unwrap()])
        .args(["--state", state.to_str().unwrap()])
        .env("MULTICA_URL", URL)
        .env("MULTICA_WORKSPACE", WORKSPACE)
        .env_remove("MULTICA_API_TOKEN")
        .output()
        .expect("the binary runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn check(name: &str, stdout: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    let Ok(expected) = std::fs::read_to_string(&path) else {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, stdout).unwrap();
        panic!("recorded {name}: run the test again");
    };
    assert_eq!(stdout, expected, "{name}");
}

#[test]
fn ac28b_the_json_document_is_byte_identical_to_the_recorded_goldens() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("factory.yaml");
    std::fs::write(&config_path, config()).unwrap();
    let empty_state = dir.path().join("empty.db");
    check(
        "stats_empty.json",
        &stats(dir.path(), &config_path, &empty_state),
    );
    let state = dir.path().join("state.db");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(seed(&state));
    check(
        "stats_seeded.json",
        &stats(dir.path(), &config_path, &state),
    );
}
