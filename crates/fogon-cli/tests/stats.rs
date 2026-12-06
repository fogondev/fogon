//! `fogon stats` as a user runs it: the real binary, a temporary `factory.yaml` and state file
//! (seeded through the state store, as `fogon sync --apply` would leave it) and a simulated
//! Multica. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic
#![allow(clippy::format_push_string)]

#[path = "../../fogon-multica/tests/support/mod.rs"]
mod support;

use std::path::PathBuf;
use std::process::Command;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use fogon_core::factory::application::StateStore;
use fogon_core::factory::domain::{
    NewAgent, NewProject, NewRuntime, Provider, RemoteId, Role, RuntimeKind, StateScope,
};
use fogon_core::shared::domain::Name;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};
use support::{Recorded, Reply, Server};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const PROJECT: &str = "55555555-5555-4555-8555-555555555555";
const DEV_AGENT: &str = "33333333-3333-4333-8333-333333333333";
const ISSUE_1: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ISSUE_2: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const MARKER: &str = "PRIVATE-MARKER-9f3";
const ROLES: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];

#[derive(Default)]
struct Sim {
    updated_at: String,
    unauthorized: bool,
}

impl Sim {
    fn handle(&self, request: &Recorded) -> Reply {
        let path = request.path.split('?').next().unwrap_or_default();
        if self.unauthorized && path.ends_with("/task-runs") {
            return Reply::status(401);
        }
        let issue = |id: &str, key: &str| {
            json!({"id": id, "identifier": key, "project_id": PROJECT, "status": "in_dev",
                   "title": MARKER, "updated_at": self.updated_at, "last_activity_at": self.updated_at})
        };
        let run = |id: &str, issue: &str, agent: Option<&str>, started: &str, input: u64| {
            json!({"id": id, "issue_id": issue, "agent_id": agent, "status": "completed",
                   "created_at": started, "started_at": started, "completed_at": started,
                   "result": {"output": MARKER}, "attribution": {"email": format!("{MARKER}@x.dev")},
                   "trigger_summary": MARKER,
                   "usage": [{"provider": "claude", "model": "claude-sonnet-5-5", "input_tokens": input,
                              "output_tokens": 2, "cache_read_tokens": 3, "cache_write_tokens": 4}]})
        };
        let ok = |value: &Value| Reply::json(200, &value.to_string());
        match path {
            "/api/workspaces" => ok(&json!([{"id": WS_ID, "slug": WORKSPACE}])),
            "/api/issues" => ok(
                &json!({"issues": [issue(ISSUE_1, "FOGO-1"), issue(ISSUE_2, "FOGO-2")],
                                        "has_more": false}),
            ),
            p if p == format!("/api/issues/{ISSUE_1}/task-runs") => ok(&json!([
                run(
                    "r0000001-0000-4000-8000-000000000001",
                    ISSUE_1,
                    Some(DEV_AGENT),
                    "2026-12-02T10:00:00Z",
                    100
                ),
                run(
                    "r0000001-0000-4000-8000-000000000002",
                    ISSUE_1,
                    None,
                    "2026-12-03T10:00:00Z",
                    200
                ),
            ])),
            p if p == format!("/api/issues/{ISSUE_2}/task-runs") => ok(&json!([
                run(
                    "r0000001-0000-4000-8000-000000000003",
                    ISSUE_2,
                    Some(DEV_AGENT),
                    "2026-12-04T10:00:00Z",
                    300
                ),
                run(
                    "r0000001-0000-4000-8000-000000000004",
                    ISSUE_2,
                    None,
                    "2026-11-01T10:00:00Z",
                    9000
                ),
            ])),
            _ => Reply::status(404),
        }
    }
}

struct World {
    server: Server,
    sim: Arc<Mutex<Sim>>,
    dir: tempfile::TempDir,
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl World {
    fn new() -> Self {
        let sim = Arc::new(Mutex::new(Sim {
            updated_at: "2026-12-05T10:00:00Z".into(),
            unauthorized: false,
        }));
        let shared = Arc::clone(&sim);
        let server = Server::start(move |request| shared.lock().unwrap().handle(request));
        let dir = tempfile::tempdir().unwrap();
        let world = Self { server, sim, dir };
        let mut text = String::from(
            "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nmemory:\n  repo: https://github.com/fogondev/brigade-memory\nagents:\n",
        );
        for role in ROLES {
            text.push_str(&format!(
                "  - name: {role}\n    role: {role}\n    provider: claude-code\n    runtime: local\n"
            ));
        }
        text.push_str("projects:\n  - name: fogon\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\n    team:\n");
        for role in ROLES {
            text.push_str(&format!("      - {role}\n"));
        }
        text.push_str("human:\n  language: es\n");
        std::fs::write(world.config_path(), text).unwrap();
        world
    }

    fn config_path(&self) -> PathBuf {
        self.dir.path().join("factory.yaml")
    }

    fn state_path(&self) -> PathBuf {
        self.dir.path().join("state.db")
    }

    /// What `fogon sync --apply` leaves in the state: a runtime, the developer agent, a project.
    fn seed_state(&self) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let host = self.server.url.trim_start_matches("http://");
            let scope = StateScope::new(format!("multica:{host}/{WORKSPACE}")).unwrap();
            let store = SqliteStateStore::open(&self.state_path()).await.unwrap();
            let name = |n: &str| Name::from_str(n).unwrap();
            let rt = store
                .insert_runtime(
                    &scope,
                    NewRuntime {
                        name: name("local"),
                        kind: RuntimeKind::Host,
                        remote_id: RemoteId::new("rt-1").unwrap(),
                    },
                )
                .await
                .unwrap();
            let agent = store
                .insert_agent(
                    &scope,
                    NewAgent {
                        name: name("developer"),
                        role: Role::Developer,
                        provider: Provider::ClaudeCode,
                        runtime: rt.id,
                        remote_id: RemoteId::new(DEV_AGENT).unwrap(),
                    },
                )
                .await
                .unwrap();
            store
                .insert_project(
                    &scope,
                    NewProject {
                        name: name("fogon"),
                        home_repo: "https://github.com/fogondev/fogon".into(),
                        team: vec![agent.id],
                        remote_id: RemoteId::new(PROJECT).unwrap(),
                    },
                )
                .await
                .unwrap();
        });
    }

    fn stats(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .current_dir(self.dir.path())
            .arg("stats")
            .args(args)
            .args(["--config", self.config_path().to_str().unwrap()])
            .args(["--state", self.state_path().to_str().unwrap()])
            .env("MULTICA_URL", &self.server.url)
            .env("MULTICA_API_TOKEN", TOKEN)
            .env("MULTICA_WORKSPACE", WORKSPACE)
            .output()
            .expect("the binary runs");
        let run = Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        assert!(
            !run.stdout.contains(TOKEN) && !run.stderr.contains(TOKEN),
            "the token leaked"
        );
        run
    }

    fn run_requests(&self) -> usize {
        self.server
            .requests()
            .iter()
            .filter(|r| r.path.ends_with("/task-runs"))
            .count()
    }
}

const PERIOD: [&str; 4] = ["--since", "2026-12-01", "--until", "2026-12-31"];

#[test]
fn ac1_ac12_collection_prints_the_summary_and_the_grand_total_of_the_period() {
    let world = World::new();
    world.seed_state();
    let run = world.stats(&PERIOD);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stderr.starts_with("contacting 127.0.0.1:"),
        "{}",
        run.stderr
    );
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(
        lines[0],
        "Period: 2026-12-01T00:00:00Z .. 2026-12-31T00:00:00Z  (collected: 2 issues, 2 fetched, 4 new runs, 0 updated)"
    );
    // Three runs are in December (the fourth ran in November): 100 + 200 + 300 input tokens.
    assert_eq!(
        lines[1],
        "Total: 3 runs, input 600, output 6, cache_read 9, cache_write 12, total 627 tokens"
    );
    assert_eq!(lines.len(), 2);
}

#[test]
fn ac4_ac6_a_second_collection_fetches_nothing_and_full_fetches_everything() {
    let world = World::new();
    world.seed_state();
    world.stats(&PERIOD);
    assert_eq!(world.run_requests(), 2);
    let again = world.stats(&PERIOD);
    assert!(
        again
            .stdout
            .contains("(collected: 2 issues, 0 fetched, 0 new runs, 0 updated)"),
        "{}",
        again.stdout
    );
    assert_eq!(world.run_requests(), 2, "no request to /task-runs");
    assert!(
        again.stdout.contains("Total: 3 runs, input 600"),
        "{}",
        again.stdout
    );
    let full = world.stats(&[PERIOD[0], PERIOD[1], PERIOD[2], PERIOD[3], "--full"]);
    assert!(
        full.stdout
            .contains("(collected: 2 issues, 2 fetched, 0 new runs, 0 updated)"),
        "{}",
        full.stdout
    );
    assert_eq!(world.run_requests(), 4);
    // A change in Multica fetches the issues again.
    world.sim.lock().unwrap().updated_at = "2026-12-06T10:00:00Z".into();
    let changed = world.stats(&PERIOD);
    assert!(changed.stdout.contains("2 fetched"), "{}", changed.stdout);
}

#[test]
fn ac7_nothing_outside_the_fields_read_reaches_the_state_file() {
    let world = World::new();
    world.seed_state();
    assert_eq!(world.stats(&PERIOD).code, Some(0));
    let mut stored = Vec::new();
    for entry in std::fs::read_dir(world.dir.path()).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("state.db")
        {
            stored.extend(std::fs::read(path).unwrap());
        }
    }
    let contains = |needle: &str| stored.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(contains("claude-sonnet-5-5"), "the usage was stored");
    assert!(contains("FOGO-1"), "the issues were stored");
    assert!(
        !contains(MARKER),
        "private content reached the database file"
    );
}

#[test]
fn ac9_without_projects_it_fails_before_any_request() {
    let world = World::new();
    let run = world.stats(&[]);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("fogon sync --apply"), "{}", run.stderr);
    assert!(run.stderr.contains("fogon adopt"), "{}", run.stderr);
    assert_eq!(world.server.requests().len(), 0);
}

#[test]
fn ac10_a_401_fails_and_keeps_the_token_out_of_every_stream() {
    let world = World::new();
    world.seed_state();
    world.sim.lock().unwrap().unauthorized = true;
    let run = world.stats(&PERIOD);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("rejected the credentials"),
        "{}",
        run.stderr
    );
    assert_eq!(run.stdout, "");
}

#[test]
fn ac13_bad_periods_are_usage_errors_before_any_request() {
    let world = World::new();
    world.seed_state();
    for args in [
        vec!["--since", "0d"],
        vec!["--since", "3651d"],
        vec!["--since", "yesterday"],
        vec!["--since", "2026-12-31", "--until", "2026-12-01"],
        vec!["--since", "2026-12-01", "--until", "2026-12-01"],
        vec!["--until", "nonsense"],
    ] {
        let run = world.stats(&args);
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
    }
    assert_eq!(world.server.requests().len(), 0);
}

#[test]
fn ac13_the_default_period_is_seven_days_and_spans_are_accepted() {
    let world = World::new();
    world.seed_state();
    for args in [
        vec![],
        vec!["--since", "24h"],
        vec!["--since", "2026-12-01T10:00:00-03:00"],
    ] {
        let run = world.stats(&args);
        assert_eq!(run.code, Some(0), "{args:?}: {}{}", run.stdout, run.stderr);
        assert!(run.stdout.starts_with("Period: "), "{}", run.stdout);
    }
}
