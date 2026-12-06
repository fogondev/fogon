//! `fogon sync`, `fogon adopt` and `fogon forget` as a user runs them: the real binary, a
//! temporary `factory.yaml` and state file, and a simulated Multica that keeps its own state.
//! Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)]
// test code may panic
// Test-only style lints: the numbers are tiny, the simulation is one big router and building a
// YAML text with `format!` appends reads best.
#![allow(
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::format_push_string,
    clippy::too_many_lines
)]

#[path = "../../fogon-multica/tests/support/mod.rs"]
mod support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use support::{Recorded, Reply, Server};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const RUNTIME: &str = "00000000-0000-4000-8000-0000000000a1";
const DAEMON: &str = "00000000-0000-4000-8000-0000000000d1";
const ROLES: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

// ---- the simulated Multica -------------------------------------------------------------------

struct Sim {
    statuses: Vec<String>,
    repos: Vec<Value>,
    agents: Vec<Value>,
    workflows: Vec<Value>,
    projects: Vec<Value>,
    resources: HashMap<String, Vec<Value>>,
    next: u32,
}

impl Sim {
    fn new() -> Self {
        Self {
            statuses: ["backlog", "todo", "blocked", "done", "cancelled"]
                .map(String::from)
                .to_vec(),
            repos: Vec::new(),
            agents: Vec::new(),
            workflows: Vec::new(),
            projects: Vec::new(),
            resources: HashMap::new(),
            next: 1000,
        }
    }

    fn id(&mut self) -> String {
        self.next += 1;
        uuid(self.next)
    }

    fn find<'a>(items: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
        items.iter_mut().find(|item| item["id"] == id)
    }

    fn handle(&mut self, request: &Recorded) -> Reply {
        let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
        let path = request.path.trim_start_matches('/');
        let parts: Vec<&str> = path.split('/').collect();
        let ok = |value: &Value| Reply::json(200, &value.to_string());
        match (request.method.as_str(), parts.as_slice()) {
            ("GET", ["api", "workspaces"]) => ok(&json!([{
                "id": uuid(1), "slug": WORKSPACE, "repos": self.repos
            }])),
            ("PATCH", ["api", "workspaces", _]) => {
                self.repos = body["repos"].as_array().cloned().unwrap_or_default();
                ok(&json!({}))
            }
            ("GET", ["api", "issue-statuses"]) => {
                let rows: Vec<Value> = self.statuses.iter().map(|k| json!({"key": k})).collect();
                ok(&json!({"statuses": rows}))
            }
            ("POST", ["api", "issue-statuses"]) => {
                self.statuses
                    .push(body["key"].as_str().unwrap_or_default().to_owned());
                Reply::json(201, "{}")
            }
            ("GET", ["api", "runtimes"]) => ok(&json!([{
                "id": RUNTIME, "daemon_id": DAEMON, "name": "Claude (m1)", "custom_name": null,
                "provider": "claude", "runtime_mode": "local", "status": "online"
            }])),
            ("GET", ["api", "agents"]) => ok(&Value::Array(self.agents.clone())),
            ("POST", ["api", "agents"]) => {
                let id = self.id();
                let mut agent = body;
                agent["id"] = json!(id);
                agent["custom_env"] = json!({});
                self.agents.push(agent);
                Reply::json(201, &json!({"id": id}).to_string())
            }
            ("PUT", ["api", "agents", id]) => match Self::find(&mut self.agents, id) {
                Some(agent) => {
                    for (key, value) in body.as_object().cloned().unwrap_or_default() {
                        agent[key] = value;
                    }
                    ok(&json!({}))
                }
                None => Reply::status(404),
            },
            ("POST", ["api", "agents", id, "archive"]) => match Self::find(&mut self.agents, id) {
                Some(agent) => {
                    agent["archived_at"] = json!("2026-12-06T00:00:00Z");
                    ok(&json!({}))
                }
                None => Reply::status(404),
            },
            ("GET", ["api", "issue-workflows"]) => ok(&json!({"workflows": self.workflows})),
            ("POST", ["api", "issue-workflows"]) => {
                let id = self.id();
                let mut workflow = body;
                workflow["id"] = json!(id);
                workflow["is_default"] = json!(false);
                workflow["project_ids"] = json!([]);
                self.workflows.push(workflow);
                Reply::json(201, &json!({"id": id}).to_string())
            }
            ("PATCH", ["api", "issue-workflows", id]) => {
                match Self::find(&mut self.workflows, id) {
                    Some(workflow) => {
                        for key in ["name", "description", "steps"] {
                            workflow[key] = body[key].clone();
                        }
                        ok(&json!({}))
                    }
                    None => Reply::status(404),
                }
            }
            ("GET", ["api", "projects"]) => ok(&json!({"projects": self.projects})),
            ("POST", ["api", "projects"]) => self.create_project(&body),
            ("PUT", ["api", "projects", id]) => match Self::find(&mut self.projects, id) {
                Some(project) => {
                    project["title"] = body["title"].clone();
                    ok(&json!({}))
                }
                None => Reply::status(404),
            },
            ("POST", ["api", "projects", id, "archive"]) => {
                match Self::find(&mut self.projects, id) {
                    Some(project) => {
                        project["archived_at"] = json!("2026-12-06T00:00:00Z");
                        ok(&json!({}))
                    }
                    None => Reply::status(404),
                }
            }
            ("POST", ["api", "projects", id, "workflow"]) => {
                match Self::find(&mut self.projects, id) {
                    Some(project) => {
                        project["workflow_id"] = body["workflow_id"].clone();
                        ok(&json!({}))
                    }
                    None => Reply::status(404),
                }
            }
            ("GET", ["api", "projects", id, "resources"]) => {
                let rows = self.resources.get(*id).cloned().unwrap_or_default();
                ok(&json!({"resources": rows}))
            }
            ("POST", ["api", "projects", id, "resources"]) => {
                let mut resource = body;
                resource["id"] = json!(self.id());
                self.resources
                    .entry((*id).to_owned())
                    .or_default()
                    .push(resource);
                Reply::json(201, "{}")
            }
            ("DELETE", ["api", "projects", id, "resources", resource]) => {
                let list = self.resources.entry((*id).to_owned()).or_default();
                list.retain(|r| r["id"] != *resource);
                ok(&json!({}))
            }
            _ => Reply::status(404),
        }
    }

    fn create_project(&mut self, body: &Value) -> Reply {
        let id = self.id();
        let workflow = body["workflow_id"].clone();
        self.projects
            .push(json!({"id": id, "title": body["title"], "workflow_id": workflow}));
        let mut rows = Vec::new();
        for resource in body["resources"].as_array().cloned().unwrap_or_default() {
            let mut row = resource;
            row["id"] = json!(self.id());
            rows.push(row);
        }
        self.resources.insert(id.clone(), rows);
        if let Some(flow) = self.workflows.iter_mut().find(|w| w["id"] == workflow) {
            flow["project_ids"].as_array_mut().unwrap().push(json!(id));
        }
        Reply::json(201, &json!({"id": id}).to_string())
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
        let sim = Arc::new(Mutex::new(Sim::new()));
        let shared = Arc::clone(&sim);
        let server = Server::start(move |request| shared.lock().unwrap().handle(request));
        let dir = tempfile::tempdir().unwrap();
        let world = Self { server, sim, dir };
        world.write_config(&Self::config(true, true));
        world
    }

    fn config(other_repo: bool, memory: bool) -> String {
        let mut text = String::from(
            "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\n",
        );
        if memory {
            text.push_str("memory:\n  repo: https://github.com/fogondev/brigade-memory\n");
        }
        text.push_str("agents:\n");
        for role in ROLES {
            text.push_str(&format!(
                "  - name: {role}\n    role: {role}\n    provider: claude-code\n    runtime: local\n"
            ));
        }
        text.push_str("projects:\n  - name: fogon\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\n");
        if other_repo {
            text.push_str("      - url: https://github.com/fogondev/other\n");
        }
        text.push_str("    team:\n");
        for role in ROLES {
            text.push_str(&format!("      - {role}\n"));
        }
        text.push_str("human:\n  language: es\n");
        text
    }

    fn write_config(&self, text: &str) {
        std::fs::write(self.config_path(), text).unwrap();
    }

    fn config_path(&self) -> PathBuf {
        self.dir.path().join("factory.yaml")
    }

    fn state_path(&self) -> PathBuf {
        self.dir.path().join("state.db")
    }

    fn fogon(&self, args: &[&str]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .current_dir(self.dir.path())
            .args(args)
            .args(["--config", self.config_path().to_str().unwrap()])
            .args(["--state", self.state_path().to_str().unwrap()])
            .env("MULTICA_URL", &self.server.url)
            .env("MULTICA_API_TOKEN", TOKEN)
            .env("MULTICA_WORKSPACE", WORKSPACE);
        let output = command.output().expect("the binary runs");
        let run = Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        // AC21: the token is in neither stream, whatever happened.
        assert!(!run.stdout.contains(TOKEN), "stdout: {}", run.stdout);
        assert!(!run.stderr.contains(TOKEN), "stderr: {}", run.stderr);
        run
    }

    fn writes(&self) -> Vec<String> {
        self.server
            .requests()
            .iter()
            .filter(|r| r.method != "GET")
            .map(|r| format!("{} {}", r.method, r.path))
            .collect()
    }

    fn requests(&self) -> usize {
        self.server.requests().len()
    }

    /// The fingerprint printed by `fogon sync`.
    fn plan(&self) -> (Run, String) {
        let run = self.fogon(&["sync"]);
        let fingerprint = run
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix("Plan fingerprint: "))
            .unwrap_or_default()
            .to_owned();
        (run, fingerprint)
    }

    fn apply(&self, fingerprint: &str, confirm: bool) -> Run {
        let mut args = vec!["sync", "--apply", fingerprint];
        if confirm {
            args.push("--confirm-deletes");
        }
        self.fogon(&args)
    }

    fn sync_everything(&self) {
        let (_, fingerprint) = self.plan();
        let run = self.apply(&fingerprint, false);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    }
}

fn state_bytes(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

// ---- tests -----------------------------------------------------------------------------------

#[test]
fn the_plan_names_the_destination_changes_nothing_and_ends_with_a_fingerprint() {
    let world = World::new();
    let (run, fingerprint) = world.plan();
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.starts_with("contacting 127.0.0.1:"),
        "{}",
        run.stdout
    );
    assert_eq!(fingerprint.len(), 16);
    assert!(
        run.stdout.contains("Apply it with: fogon sync --apply"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("+ create chief-of-staff"),
        "{}",
        run.stdout
    );
    assert_eq!(
        world.writes(),
        Vec::<String>::new(),
        "a plan sends no write"
    );
}

#[test]
fn ac14_apply_creates_everything_and_the_next_sync_is_empty() {
    let world = World::new();
    let (_, fingerprint) = world.plan();
    let run = world.apply(&fingerprint, false);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("created agent architect"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("(succeeded)"), "{}", run.stdout);

    let sim = world.sim.lock().unwrap();
    assert_eq!(sim.agents.len(), 5);
    assert_eq!(sim.workflows.len(), 1);
    assert_eq!(sim.projects.len(), 1);
    assert_eq!(sim.repos.len(), 3);
    assert_eq!(sim.agents[0]["visibility"], "workspace");
    drop(sim);

    let (again, _) = world.plan();
    assert_eq!(again.code, Some(0));
    assert!(
        again
            .stdout
            .contains("No changes. Multica matches factory.yaml."),
        "{}",
        again.stdout
    );
    let state = state_bytes(&world.state_path());
    assert!(!state.is_empty());
    let text = String::from_utf8_lossy(&state);
    assert!(!text.contains(TOKEN), "AC21: the token is never stored");
}

#[test]
fn ac15_a_wrong_or_stale_fingerprint_changes_nothing() {
    let world = World::new();
    let (_, fingerprint) = world.plan();

    let wrong = world.apply("0000000000000000", false);
    assert_eq!(wrong.code, Some(1));
    assert!(
        wrong
            .stderr
            .contains("the plan changed since it was reviewed"),
        "{}",
        wrong.stderr
    );
    assert!(wrong.stderr.contains("another Fogón version"));

    world.write_config(&World::config(false, true));
    let stale = world.apply(&fingerprint, false);
    assert_eq!(stale.code, Some(1));
    assert!(stale.stderr.contains("expected"), "{}", stale.stderr);
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[test]
fn ac16_deletes_need_the_flag_and_archive_never_delete() {
    let world = World::new();
    world.sync_everything();
    world.write_config(&World::config(false, true));

    let (plan, fingerprint) = world.plan();
    assert!(
        plan.stdout.contains("DELETES (need --confirm-deletes)"),
        "{}",
        plan.stdout
    );
    assert!(
        plan.stdout
            .contains("- detach repo https://github.com/fogondev/other"),
        "{}",
        plan.stdout
    );
    let before = world.writes().len();
    let refused = world.apply(&fingerprint, false);
    assert_eq!(refused.code, Some(1));
    assert!(
        refused.stderr.contains("add --confirm-deletes"),
        "{}",
        refused.stderr
    );
    assert_eq!(world.writes().len(), before, "no write without the flag");

    let applied = world.apply(&fingerprint, true);
    assert_eq!(
        applied.code,
        Some(0),
        "{}{}",
        applied.stdout,
        applied.stderr
    );
    assert!(
        world
            .writes()
            .iter()
            .any(|w| w.starts_with("DELETE /api/projects/") && w.contains("/resources/"))
    );
    assert_eq!(
        world.sim.lock().unwrap().repos.len(),
        2,
        "the repo sync added is removed"
    );

    // Removing the project and the agents archives them: nothing is ever deleted.
    let without_projects = "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nmemory:\n  repo: https://github.com/fogondev/brigade-memory\n";
    world.write_config(without_projects);
    let (_, fingerprint) = world.plan();
    let run = world.apply(&fingerprint, true);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let writes = world.writes();
    assert!(writes.iter().any(|w| w.contains("/archive")));
    assert!(
        !writes
            .iter()
            .any(|w| w.starts_with("DELETE /api/projects/") && !w.contains("/resources/"))
    );
    let sim = world.sim.lock().unwrap();
    assert!(sim.projects.iter().all(|p| p["archived_at"].is_string()));
    assert!(sim.agents.iter().all(|a| a["archived_at"].is_string()));
}

#[test]
fn ac18_adopting_the_handmade_brigade_writes_nothing_and_keeps_unowned_fields() {
    let world = World::new();
    {
        let mut sim = world.sim.lock().unwrap();
        sim.statuses.extend(
            [
                "spec_ready",
                "design_review",
                "in_dev",
                "integration",
                "security_review",
                "ready_for_human",
            ]
            .map(String::from),
        );
        for (i, role) in ROLES.iter().enumerate() {
            let id = uuid(10 + i as u32);
            sim.agents.push(json!({
                "id": id, "name": format!("Hand {role}"), "description": "by hand",
                "instructions": "by hand", "runtime_id": RUNTIME,
                "model": "opus", "custom_env": {"CLAUDE_CODE_OAUTH_TOKEN": "keep-me"}
            }));
        }
        sim.workflows.push(json!({
            "id": uuid(20), "name": "Fogón brigade (fogon)", "description": "by hand",
            "is_default": false, "project_ids": [uuid(30)], "steps": []
        }));
        sim.projects
            .push(json!({"id": uuid(30), "title": "fogon", "workflow_id": uuid(20)}));
        sim.repos = vec![
            json!({"url": "https://github.com/fogondev/fogon", "extra": 1}),
            json!({"url": "https://github.com/fogondev/other"}),
            json!({"url": "https://github.com/fogondev/brigade-memory"}),
        ];
        let resources = ["fogon", "other"]
            .iter()
            .enumerate()
            .map(|(i, name)| {
                json!({
                    "id": uuid(40 + i as u32), "resource_type": "github_repo",
                    "resource_ref": {"url": format!("https://github.com/fogondev/{name}")}
                })
            })
            .collect();
        sim.resources.insert(uuid(30), resources);
    }

    // Arguments are validated before anything is read or contacted.
    let invalid = world.fogon(&["adopt", "agent", "architect", "not-a-uuid"]);
    assert_eq!(invalid.code, Some(1));
    assert!(invalid.stderr.contains("error:"), "{}", invalid.stderr);
    assert_eq!(world.requests(), 0);
    assert!(!world.state_path().exists());

    for (i, role) in ROLES.iter().enumerate() {
        let run = world.fogon(&["adopt", "agent", role, &uuid(10 + i as u32)]);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    }
    let project = world.fogon(&["adopt", "project", "fogon", &uuid(30)]);
    assert_eq!(
        project.code,
        Some(0),
        "{}{}",
        project.stdout,
        project.stderr
    );
    assert!(
        project.stdout.contains("and its workflow"),
        "{}",
        project.stdout
    );
    assert_eq!(
        world.writes(),
        Vec::<String>::new(),
        "adopt never writes to Multica"
    );

    let (plan, fingerprint) = world.plan();
    assert_eq!(plan.code, Some(0), "{}{}", plan.stdout, plan.stderr);
    assert!(!plan.stdout.contains("+ create"), "{}", plan.stdout);
    assert!(!plan.stdout.contains("DELETES"), "{}", plan.stdout);
    assert!(
        plan.stdout.contains("~ update chief-of-staff"),
        "{}",
        plan.stdout
    );

    let run = world.apply(&fingerprint, false);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let sim = world.sim.lock().unwrap();
    for agent in &sim.agents {
        assert_eq!(agent["model"], "opus", "AC19: unowned fields survive");
        assert_eq!(agent["custom_env"]["CLAUDE_CODE_OAUTH_TOKEN"], "keep-me");
        assert_ne!(agent["instructions"], "by hand");
    }
    assert_eq!(
        sim.repos[0]["extra"], 1,
        "registry entries come back as received"
    );
    drop(sim);

    let forget = world.fogon(&["forget", "project", "fogon"]);
    assert_eq!(forget.code, Some(0), "{}{}", forget.stdout, forget.stderr);
    assert!(
        !forget.stdout.starts_with("contacting"),
        "{}",
        forget.stdout
    );
    let again = world.fogon(&["forget", "project", "fogon"]);
    assert_eq!(again.code, Some(1));
    assert!(again.stderr.contains("is not tracked"), "{}", again.stderr);
}

#[test]
fn blockers_print_the_plan_and_exit_one_and_apply_refuses_it() {
    let world = World::new();
    world.write_config(&World::config(true, false));
    let (run, _) = world.plan();
    assert_eq!(run.code, Some(1));
    assert!(run.stdout.contains("Blocked:"), "{}", run.stdout);
    assert!(run.stdout.contains("memory.repo"), "{}", run.stdout);
    let refused = world.apply("0123456789abcdef", false);
    assert_eq!(refused.code, Some(1));
    assert!(
        refused.stderr.contains("the plan is blocked"),
        "{}",
        refused.stderr
    );
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[test]
fn a_project_that_appears_after_the_plan_blocks_apply_before_any_write() {
    let world = World::new();
    let (_, fingerprint) = world.plan();
    // Someone creates an unmanaged project with the same title between plan and apply.
    let collision = json!({"id": uuid(1), "title": "fogon", "workflow_id": null});
    world.sim.lock().unwrap().projects.push(collision);
    let run = world.apply(&fingerprint, false);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("the plan is blocked"), "{}", run.stderr);
    assert!(run.stderr.contains("adopt it with"), "{}", run.stderr);
    assert_eq!(world.writes(), Vec::<String>::new());
}
