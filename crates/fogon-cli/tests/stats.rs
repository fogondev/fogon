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
    NewAgent, NewProject, NewRuntime, Provider, RemoteId, RuntimeKind, StateScope,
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
const MEMBER: &str = "99999999-9999-4999-8999-999999999999";
const ISSUE_1: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ISSUE_2: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const MARKER: &str = "PRIVATE-MARKER-9f3";
/// A token-like string in the output of a tool that is not a refusal: it must never be kept.
const SECRET: &str = "sk-live-NOT-A-REFUSAL-7c1";
/// An issue title is kept since FOGO-89 (ADR 0015, Decision 6); descriptions and the rest are not.
const TITLE: &str = "A title the board shows";

#[derive(Default)]
struct Sim {
    updated_at: String,
    unauthorized: bool,
    model: String,
    /// Whether the timeline of the second issue comes with `X-Timeline-Truncated: activity`.
    truncated: bool,
}

impl Sim {
    fn handle(&self, request: &Recorded) -> Reply {
        let path = request.path.split('?').next().unwrap_or_default();
        if self.unauthorized && path.ends_with("/task-runs") {
            return Reply::status(401);
        }
        let issue = |id: &str, key: &str| {
            json!({"id": id, "identifier": key, "project_id": PROJECT, "status": "in_dev",
                   "title": TITLE, "description": MARKER,
                   "updated_at": self.updated_at, "last_activity_at": self.updated_at})
        };
        let run = |id: &str, issue: &str, agent: Option<&str>, started: &str, input: u64| {
            json!({"id": id, "issue_id": issue, "agent_id": agent, "status": "completed",
                   "created_at": started, "started_at": started, "completed_at": started,
                   "result": {"output": MARKER}, "attribution": {"email": format!("{MARKER}@x.dev")},
                   "trigger_summary": MARKER,
                   "usage": [{"provider": "claude", "model": self.model, "input_tokens": input,
                              "output_tokens": 2, "cache_read_tokens": 3, "cache_write_tokens": 4}]})
        };
        let ok = |value: &Value| Reply::json(200, &value.to_string());
        match path {
            "/api/workspaces" => ok(&json!([{"id": WS_ID, "slug": WORKSPACE}])),
            "/api/issues" => ok(
                &json!({"issues": [issue(ISSUE_1, "FOGO-1"), issue(ISSUE_2, "FOGO-2")],
                                        "total": 2}),
            ),
            p if p == format!("/api/issues/{ISSUE_1}/task-runs") => ok(&json!([
                run(
                    "e0000001-0000-4000-8000-000000000001",
                    ISSUE_1,
                    Some(DEV_AGENT),
                    "2026-12-02T10:00:00Z",
                    100
                ),
                run(
                    "e0000001-0000-4000-8000-000000000002",
                    ISSUE_1,
                    None,
                    "2026-12-03T10:00:00Z",
                    200
                ),
            ])),
            p if p == format!("/api/issues/{ISSUE_2}/task-runs") => ok(&json!([
                run(
                    "e0000001-0000-4000-8000-000000000003",
                    ISSUE_2,
                    Some(DEV_AGENT),
                    "2026-12-04T10:00:00Z",
                    300
                ),
                run(
                    "e0000001-0000-4000-8000-000000000004",
                    ISSUE_2,
                    None,
                    "2026-11-01T10:00:00Z",
                    9000
                ),
            ])),
            p if p.ends_with("/timeline") => self.timeline(p),
            p if p.starts_with("/api/tasks/") && p.ends_with("/messages") => Self::messages(p),
            p if p == format!("/api/issues/{ISSUE_1}/comments") => ok(&Self::comments()),
            _ => Reply::status(404),
        }
    }

    /// The messages of a run, as `listTaskMessages` sends them. Every output carries a marker that
    /// must never be kept; only the guard's refusal lines are. The last run is gone (404).
    fn messages(path: &str) -> Reply {
        let tool = |seq: u64| json!({"seq": seq, "type": "tool_use", "tool": "Bash", "input": {"command": MARKER}});
        let result = |seq: u64, output: String| json!({"seq": seq, "type": "tool_result", "tool": "Bash", "output": output});
        let refused = |seq: u64, role: &str, reason: &str| {
            result(
                seq,
                format!(
                    "PreToolUse:Bash hook error: [/opt/fogon/bin/fogon guard --policy /home/agent/.fogon/roles/{role}/policy.json]: fogon policy ({role}): {reason}\n{MARKER}"
                ),
            )
        };
        let text = |seq: u64| json!({"seq": seq, "type": "text", "content": MARKER});
        let rows = if path.contains("-000000000001/") {
            json!([
                text(1),
                tool(2),
                result(3, format!("token={SECRET} {MARKER}")),
                tool(4),
                refused(
                    5,
                    "developer",
                    "developer has not posted a handoff for in_dev -> integration in this visit of in_dev"
                ),
                tool(6),
                refused(
                    7,
                    "developer",
                    "developer has not posted a handoff for in_dev -> qa_review in this visit of in_dev"
                ),
            ])
        } else if path.contains("-000000000002/") {
            json!([tool(1), result(2, "ok".into()), tool(3), text(4)])
        } else if path.contains("-000000000003/") {
            json!([
                tool(1),
                tool(2),
                tool(3),
                tool(4),
                refused(5, "ciso", "ciso blocked 3 files of FOGO-2"),
            ])
        } else {
            return Reply::status(404);
        };
        Reply::json(200, &rows.to_string())
    }

    /// The comments of issue 1: a handoff, a verdict, an agent comment with no header, one with a
    /// header that never closes, and a member's. Every body carries `MARKER`, which must never be
    /// kept.
    fn comments() -> Value {
        let fenced = |header: &str| format!("```yaml\n{header}\n```\n{MARKER}");
        let by = |kind: &str, author: &str, at: &str, body: String| {
            json!({"id": format!("c-{at}"), "author_type": kind, "author_id": author,
                   "content": body, "created_at": at})
        };
        json!([
            by(
                "agent",
                DEV_AGENT,
                "2026-12-02T12:00:00Z",
                fenced("fogon: handoff\ntask: FOGO-1\ntransition: in_dev -> qa_review")
            ),
            by(
                "agent",
                DEV_AGENT,
                "2026-12-02T14:00:00Z",
                fenced("fogon: verdict\ntask: FOGO-1\ngate: qa_review\nresult: rejected")
            ),
            by(
                "agent",
                DEV_AGENT,
                "2026-12-03T08:00:00Z",
                format!("no header {MARKER}")
            ),
            by(
                "agent",
                DEV_AGENT,
                "2026-12-03T08:30:00Z",
                format!("```yaml\nfogon: handoff\n{MARKER}")
            ),
            by(
                "member",
                MEMBER,
                "2026-12-03T10:00:00Z",
                format!("please look {MARKER}")
            ),
        ])
    }

    /// The activity log of each issue: issue 1 was rejected once at `qa_review`; issue 2
    /// waited for the human and is done.
    fn timeline(&self, path: &str) -> Reply {
        let (log, cut) = if path.contains(ISSUE_1) {
            let at = |t: &str| format!("2026-12-0{t}:00Z");
            (
                json!([
                    change("a0000001", &at("2T08:00"), "todo", "in_dev"),
                    change("a0000002", &at("2T12:00"), "in_dev", "qa_review"),
                    change("a0000003", &at("2T14:00"), "qa_review", "in_dev"),
                    change("a0000004", &at("3T09:00"), "in_dev", "qa_review"),
                    {"id": "c0000001", "type": "comment", "content": MARKER,
                     "created_at": "2026-12-03T09:30:00Z"},
                    change_by(("member", MEMBER), "a0000005", &at("3T11:00"), "qa_review", "done"),
                ]),
                false,
            )
        } else {
            let (from, to) = ("qa_review", "ready_for_human");
            (
                json!([
                    change("b0000001", "2026-12-04T08:00:00Z", from, to),
                    change("b0000002", "2026-12-04T12:00:00Z", to, "done"),
                ]),
                self.truncated,
            )
        };
        let mut reply = Reply::json(200, &log.to_string());
        if cut {
            reply
                .headers
                .push(("X-Timeline-Truncated".into(), "activity".into()));
        }
        reply
    }
}

fn change(id: &str, at: &str, from: &str, to: &str) -> Value {
    change_by(("agent", DEV_AGENT), id, at, from, to)
}

fn change_by((kind, actor): (&str, &str), id: &str, at: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "type": "activity", "action": "status_changed", "created_at": at,
           "actor_type": kind, "actor_id": actor,
           "details": {"from": from, "to": to, "handoff_note": MARKER}})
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
            model: "claude-sonnet-5-5".into(),
            truncated: false,
        }));
        let shared = Arc::clone(&sim);
        let server = Server::start(move |request| shared.lock().unwrap().handle(request));
        let dir = tempfile::tempdir().unwrap();
        let world = Self { server, sim, dir };
        let text = "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n    runtime: local\nprojects:\n  - name: fogon\n    agent_profile: frontier\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\nhuman:\n  language: es\n";
        std::fs::write(world.config_path(), text).unwrap();
        world
    }

    /// Replaces the `providers` list of `factory.yaml` and appends a `pricing` section.
    fn set_billing(&self, providers: &str, pricing: &str) {
        let text = std::fs::read_to_string(self.config_path()).unwrap();
        let text = text.replace("providers:\n  - claude-code\n", providers);
        std::fs::write(self.config_path(), format!("{text}{pricing}")).unwrap();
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
            store
                .insert_agent(
                    &scope,
                    NewAgent {
                        name: name("fogon"),
                        project: Some(name("fogon")),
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
                        remote_id: RemoteId::new(PROJECT).unwrap(),
                    },
                )
                .await
                .unwrap();
        });
    }

    fn stats(&self, args: &[&str]) -> Run {
        self.stats_with(args, true)
    }

    fn stats_with(&self, args: &[&str], with_token: bool) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .current_dir(self.dir.path())
            .arg("stats")
            .args(args)
            .args(["--config", self.config_path().to_str().unwrap()])
            .args(["--state", self.state_path().to_str().unwrap()])
            .env("MULTICA_URL", &self.server.url)
            .env("MULTICA_WORKSPACE", WORKSPACE)
            .env("HOME", self.dir.path())
            .env_remove("MULTICA_API_TOKEN");
        if with_token {
            command.env("MULTICA_API_TOKEN", TOKEN);
        }
        let output = command.output().expect("the binary runs");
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
        "Period: 2026-12-01T00:00:00Z .. 2026-12-31T00:00:00Z  (collected: 2 issues, 2 fetched, 4 new runs, 0 updated, 7 new status changes)"
    );
    // Three runs are in December (the fourth ran in November): 100 + 200 + 300 input tokens.
    let total = lines.iter().find(|l| l.starts_with("Total:")).unwrap();
    assert_eq!(
        *total,
        "Total: 3 runs, input 600, output 6, cache_read 9, cache_write 12, total 627 tokens, cost ~$0.00"
    );
}

#[test]
fn ac12_tables_by_project_model_and_issue_sorted_by_total_tokens() {
    let world = World::new();
    world.seed_state();
    let run = world.stats(&PERIOD);
    let lines: Vec<&str> = run.stdout.lines().collect();
    let table = |title: &str| -> Vec<Vec<&str>> {
        let start = lines
            .iter()
            .position(|l| l.starts_with(title))
            .unwrap_or_else(|| panic!("{title} in {}", run.stdout));
        lines[start..]
            .iter()
            .take_while(|l| !l.is_empty())
            .map(|l| l.split_whitespace().collect())
            .collect()
    };
    assert_eq!(
        table("By project"),
        [
            vec![
                "By",
                "project",
                "runs",
                "input",
                "output",
                "cache_read",
                "cache_write",
                "total",
                "cost"
            ],
            vec!["fogon", "3", "600", "6", "9", "12", "627", "~$0.00"],
        ]
    );
    let model = table("By model");
    assert_eq!(
        model[1],
        [
            "claude/claude-sonnet-5-5",
            "3",
            "600",
            "6",
            "9",
            "12",
            "627",
            "~$0.00"
        ]
    );
    let issue = table("By issue");
    assert_eq!(issue[1][0], "FOGO-1");
    assert_eq!(issue[1][6], "318");
    assert_eq!(issue[2][0], "FOGO-2");
}

#[test]
fn ac14_json_is_one_object_and_nothing_else_on_stdout() {
    let world = World::new();
    world.seed_state();
    let run = world.stats(&[PERIOD[0], PERIOD[1], PERIOD[2], PERIOD[3], "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.lines().count(), 1, "{}", run.stdout);
    let value: Value = serde_json::from_str(&run.stdout).expect("stdout is JSON");
    assert_eq!(value["schema"], "fogon.stats/v2");
    assert_eq!(value["period"]["since"], "2026-12-01T00:00:00Z");
    assert_eq!(value["period"]["until"], "2026-12-31T00:00:00Z");
    assert_eq!(
        value["collection"],
        json!({"issues_seen": 2, "issues_fetched": 2, "runs_added": 4,
               "runs_updated": 0, "status_changes_added": 7, "skipped": false})
    );
    assert_eq!(
        value["total"],
        json!({"runs": 3, "input_tokens": 600, "output_tokens": 6, "cache_read_tokens": 9,
               "cache_write_tokens": 12, "total_tokens": 627,
               "cost_usd_micros": 1_291, "cost_complete": true})
    );
    assert_eq!(
        value["by_project"][0],
        json!({"project": "fogon", "runs": 3, "input_tokens": 600, "output_tokens": 6,
               "cache_read_tokens": 9, "cache_write_tokens": 12, "total_tokens": 627,
               "cost_usd_micros": 1_291, "cost_complete": true})
    );
    assert_eq!(value["by_model"][0]["provider"], "claude");
    assert_eq!(value["by_model"][0]["model"], "claude-sonnet-5-5");
    assert_eq!(value["by_issue"][0]["issue"], "FOGO-1");
    assert_eq!(value["by_issue"][1]["issue"], "FOGO-2");
}

#[test]
fn ac15_no_collect_reports_from_the_state_without_network_or_token() {
    let world = World::new();
    world.seed_state();
    assert_eq!(world.stats(&PERIOD).code, Some(0));
    let before = world.server.requests().len();
    let text = world.stats_with(
        &[PERIOD[0], PERIOD[1], PERIOD[2], PERIOD[3], "--no-collect"],
        false,
    );
    assert_eq!(text.code, Some(0), "{}", text.stderr);
    assert!(
        text.stdout.contains("(not collected: --no-collect)"),
        "{}",
        text.stdout
    );
    assert!(text.stdout.contains("Total: 3 runs, input 600"));
    assert!(!text.stderr.contains("contacting"), "{}", text.stderr);
    let json = world.stats_with(
        &[
            PERIOD[0],
            PERIOD[1],
            PERIOD[2],
            PERIOD[3],
            "--no-collect",
            "--json",
        ],
        false,
    );
    let value: Value = serde_json::from_str(&json.stdout).expect("JSON");
    assert_eq!(value["collection"]["skipped"], true);
    assert_eq!(value["total"]["runs"], 3);
    assert_eq!(world.server.requests().len(), before, "0 requests");
}

#[test]
fn ac15_no_collect_with_an_empty_state_still_reports() {
    let world = World::new();
    let run = world.stats_with(&["--no-collect"], false);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("No runs in this period."));
    assert_eq!(world.server.requests().len(), 0);
}

#[test]
fn ac4_ac6_a_second_collection_fetches_nothing_and_full_fetches_everything() {
    let world = World::new();
    world.seed_state();
    world.stats(&PERIOD);
    assert_eq!(world.run_requests(), 2);
    let again = world.stats(&PERIOD);
    assert!(
        again.stdout.contains(
            "(collected: 2 issues, 0 fetched, 0 new runs, 0 updated, 0 new status changes)"
        ),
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
        full.stdout.contains(
            "(collected: 2 issues, 2 fetched, 0 new runs, 0 updated, 0 new status changes)"
        ),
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
        contains(TITLE),
        "the titles are kept (ADR 0015, Decision 6)"
    );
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

/// The cost cell of the table row that starts with `label`, and the whole stdout on failure.
fn cost_of(stdout: &str, label: &str) -> String {
    let line = stdout.lines().find(|l| l.starts_with(label));
    let line = line.unwrap_or_else(|| unreachable!("{label} in {stdout}"));
    line.split_whitespace().last().unwrap().to_owned()
}

#[test]
fn ac17_ac18_costs_use_the_default_prices_and_the_overrides() {
    let world = World::new();
    world.seed_state();
    let json = |world: &World| -> Value {
        let run = world.stats(&[PERIOD[0], PERIOD[1], PERIOD[2], PERIOD[3], "--json"]);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
        serde_json::from_str(&run.stdout).unwrap()
    };
    // Default sonnet price: 2 + 10 + 0.10 + 2.50 per million of each counter.
    assert_eq!(json(&world)["total"]["cost_usd_micros"], 1_291);
    world.set_billing(
        "providers:\n  - claude-code\n",
        "pricing:\n  claude-sonnet-5-5: { input: 1000000, output: 0, cache_read: 0, cache_write: 0 }\n",
    );
    // 600 input tokens at 1 000 000 USD per million: exactly 600 USD.
    let value = json(&world);
    assert_eq!(value["total"]["cost_usd_micros"], 600_000_000);
    let text = world.stats(&PERIOD);
    assert_eq!(
        cost_of(&text.stdout, "claude/claude-sonnet-5-5"),
        "~$600.00"
    );
}

#[test]
fn ac19_a_subscription_provider_shows_tokens_and_no_cost() {
    let world = World::new();
    world.seed_state();
    world.set_billing(
        "providers:\n  - id: claude-code\n    billing: subscription\n",
        "",
    );
    let text = world.stats(&PERIOD);
    assert_eq!(text.code, Some(0), "{}", text.stderr);
    assert_eq!(cost_of(&text.stdout, "fogon"), "subscription");
    assert_eq!(
        cost_of(&text.stdout, "claude/claude-sonnet-5-5"),
        "subscription"
    );
    assert!(text.stdout.contains("cost subscription"), "{}", text.stdout);
    assert!(
        text.stdout
            .contains("Tokens only for subscription providers: claude-code."),
        "{}",
        text.stdout
    );
    let json = world.stats(&[PERIOD[0], PERIOD[1], PERIOD[2], PERIOD[3], "--json"]);
    let value: Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(value["total"]["cost_usd_micros"], Value::Null);
    assert_eq!(value["total"]["cost_complete"], false);
    assert_eq!(value["by_model"][0]["billing"], "subscription");
    assert_eq!(value["total"]["total_tokens"], 627);
    assert_eq!(value["subscription_providers"], json!(["claude-code"]));
}

#[test]
fn ac20_a_model_without_a_price_shows_tokens_and_is_listed() {
    let world = World::new();
    world.seed_state();
    // The default table has no price for this model once it is overridden away: use a new id by
    // pricing only a different one and pointing the simulated runs at an unknown model.
    world.sim.lock().unwrap().model = "mystery-model".into();
    let text = world.stats(&PERIOD);
    assert_eq!(text.code, Some(0), "{}", text.stderr);
    assert_eq!(cost_of(&text.stdout, "fogon"), "—");
    assert!(
        text.stdout.contains("No price for: mystery-model"),
        "{}",
        text.stdout
    );
    let json = world.stats(&[
        PERIOD[0],
        PERIOD[1],
        PERIOD[2],
        PERIOD[3],
        "--json",
        "--no-collect",
    ]);
    let value: Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(value["unpriced_models"], json!(["mystery-model"]));
    assert_eq!(value["total"]["cost_usd_micros"], Value::Null);
    assert_eq!(value["total"]["total_tokens"], 627);
}

#[test]
fn ac21_a_bad_billing_or_price_is_a_configuration_error_with_the_field_path() {
    for (providers, pricing, path) in [
        (
            "providers:\n  - id: claude-code\n    billing: monthly\n",
            "",
            "providers[0].billing",
        ),
        (
            "providers:\n  - claude-code\n",
            "pricing:\n  m: { input: 0.1234567, output: 1, cache_read: 1, cache_write: 1 }\n",
            "pricing.\"m\".input",
        ),
        (
            "providers:\n  - claude-code\n",
            "pricing:\n  m: { input: 1, output: 1, cache_read: 1 }\n",
            "pricing.\"m\".cache_write",
        ),
    ] {
        let world = World::new();
        world.set_billing(providers, pricing);
        let run = world.stats(&["--no-collect"]);
        assert_eq!(run.code, Some(2), "{}", run.stderr);
        assert!(run.stderr.contains(path), "{path}: {}", run.stderr);
    }
}

#[test]
fn ac29_collecting_the_timeline_again_stores_each_change_once() {
    let world = World::new();
    world.seed_state();
    world.stats(&PERIOD);
    let again = world.stats(&[PERIOD[0], PERIOD[1], PERIOD[2], PERIOD[3], "--full"]);
    assert!(
        again.stdout.contains("0 new status changes"),
        "{}",
        again.stdout
    );
}

#[test]
fn the_help_says_haiku_costs_of_long_prompts_are_underestimated() {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["stats", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        help.contains("Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate"),
        "{help}"
    );
    assert!(help.contains("per run, not per request"), "{help}");
    assert!(help.contains("is lower than the bill"), "{help}");
}
