//! `fogon sync`, `fogon adopt` and `fogon forget` as a user runs them: the real binary, a
//! temporary `factory.yaml` and state file, and the Multica emulator (D48), which keeps its own
//! state. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)]
// test code may panic
// Test-only style lints: the numbers are tiny and building a YAML text with `format!` appends
// reads best.
#![allow(
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::format_push_string,
    clippy::too_many_lines
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const RUNTIME: &str = "00000000-0000-4000-8000-0000000000a1";
const DAEMON: &str = "00000000-0000-4000-8000-0000000000d1";
const ROLES: [&str; 6] = [
    "chief-of-staff",
    "architect",
    "developer",
    "devops",
    "ciso",
    "qa",
];

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

/// A Multica with one workspace, the five fixed statuses and one online runtime: nothing else.
fn empty_multica() -> Emulator {
    let seed = json!({
        "token": TOKEN,
        "workspace": {"id": uuid(1), "name": "Fogón dev", "slug": WORKSPACE, "role": "owner", "repos": []},
        "statuses": [
            {"key": "backlog", "name": "Backlog", "category": "backlog"},
            {"key": "todo", "name": "Todo", "category": "unstarted"},
            {"key": "blocked", "name": "Blocked", "category": "started"},
            {"key": "done", "name": "Done", "category": "done"},
            {"key": "cancelled", "name": "Cancelled", "category": "closed"}
        ],
        "runtimes": [{
            "id": RUNTIME, "daemon_id": DAEMON, "name": "Claude (m1)", "custom_name": null,
            "provider": "claude", "runtime_mode": "local", "status": "online"
        }]
    });
    let seed = Seed::from_json(&seed.to_string()).expect("the seed is valid");
    Emulator::start(seed).expect("the emulator starts")
}

struct World {
    multica: Emulator,
    dir: tempfile::TempDir,
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let world = Self {
            multica: empty_multica(),
            dir,
        };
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
        text.push_str("projects:\n  - name: fogon\n    integration_gate: devops\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\n");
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

    /// Multica's state as the emulator holds it.
    fn multica_state(&self) -> Value {
        self.multica.state()
    }

    fn fogon(&self, args: &[&str]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .current_dir(self.dir.path())
            .args(args)
            .args(["--config", self.config_path().to_str().unwrap()])
            .args(["--state", self.state_path().to_str().unwrap()])
            .env("MULTICA_URL", self.multica.url())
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
        // The emulator is strict: fogon never sends anything outside the contract.
        assert_eq!(
            self.multica.log()["unexpected"],
            json!([]),
            "{}{}",
            run.stdout,
            run.stderr
        );
        run
    }

    /// Every request the emulator logged, as `(method, path)`.
    fn logged(&self) -> Vec<(String, String)> {
        let log = self.multica.log();
        log["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["method"].as_str().unwrap().to_owned(),
                    r["path"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn writes(&self) -> Vec<String> {
        self.logged()
            .into_iter()
            .filter(|(method, _)| method != "GET")
            .map(|(method, path)| format!("{method} {path}"))
            .collect()
    }

    fn requests(&self) -> usize {
        self.logged().len()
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

/// The elements of an array of the emulator's state.
fn list<'a>(state: &'a Value, key: &str) -> &'a Vec<Value> {
    state[key].as_array().unwrap()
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

/// AC17: a team without a `qa` agent is a blocker with the D53 hint, and nothing is applied for
/// that workflow; with one, the plan has the `QA` status, the agent and the workflow.
#[test]
fn ac17_a_team_without_qa_blocks_with_a_hint_and_a_team_with_qa_plans_it() {
    let world = World::new();
    let without = World::config(true, true)
        .replace(
            "  - name: qa\n    role: qa\n    provider: claude-code\n    runtime: local\n",
            "",
        )
        .replace("      - qa\n", "");
    assert_ne!(
        without,
        World::config(true, true),
        "the replace removed nothing"
    );
    assert!(!without.contains("role: qa"), "{without}");
    world.write_config(&without);
    let (blocked, _) = world.plan();
    let output = format!("{}{}", blocked.stdout, blocked.stderr);
    assert!(
        output.contains(
            "project fogon: the workflow needs exactly one qa in the team (found 0); add an agent with role: qa to agents and to this project's team (D53)"
        ),
        "{output}"
    );
    assert!(!output.contains("+ create workflow"), "{output}");
    assert_eq!(world.writes(), Vec::<String>::new());

    world.write_config(&World::config(true, true));
    let (plan, fingerprint) = world.plan();
    assert_eq!(plan.code, Some(0), "{}{}", plan.stdout, plan.stderr);
    // D77: the `qa` status is gone; the `qa_review` status is the one created for the QA step.
    let status_line = format!(
        "+ create {:<31}missing from the workspace catalog",
        "qa_review"
    );
    assert!(plan.stdout.contains(&status_line), "{}", plan.stdout);
    assert!(
        !plan
            .stdout
            .contains(&format!("+ create {:<31}missing from", "qa")),
        "{}",
        plan.stdout
    );
    assert!(
        plan.stdout
            .contains("+ create qa                             new in factory.yaml"),
        "{}",
        plan.stdout
    );
    assert!(plan.stdout.contains("+ create fogon"), "{}", plan.stdout);
    let run = world.apply(&fingerprint, false);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let (again, _) = world.plan();
    assert!(
        again
            .stdout
            .contains("No changes. Multica matches factory.yaml."),
        "{}",
        again.stdout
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

    let state = world.multica_state();
    assert_eq!(list(&state, "agents").len(), 6);
    assert_eq!(list(&state, "workflows").len(), 1);
    // D77: the `qa` status is gone; `qa_review` is created with its template name.
    let statuses = list(&state, "statuses");
    assert!(
        statuses.iter().all(|status| status["key"] != "qa"),
        "{statuses:?}"
    );
    let suite = statuses
        .iter()
        .find(|status| status["key"] == "qa_review")
        .expect("sync created the qa_review status");
    assert_eq!(suite["name"], "QA review");
    assert_eq!(list(&state, "projects").len(), 1);
    assert_eq!(state["workspace"]["repos"].as_array().unwrap().len(), 3);
    assert_eq!(state["agents"][0]["visibility"], "workspace");

    let (again, _) = world.plan();
    assert_eq!(again.code, Some(0));
    assert!(
        again
            .stdout
            .contains("No changes. Multica matches factory.yaml."),
        "{}",
        again.stdout
    );
    assert!(
        !again.stdout.contains("Plan fingerprint"),
        "{}",
        again.stdout
    );
    let saved = state_bytes(&world.state_path());
    assert!(!saved.is_empty());
    let text = String::from_utf8_lossy(&saved);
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
        world.multica_state()["workspace"]["repos"]
            .as_array()
            .unwrap()
            .len(),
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
    let state = world.multica_state();
    assert!(
        list(&state, "projects")
            .iter()
            .all(|p| p["archived_at"].is_string())
    );
    assert!(
        list(&state, "agents")
            .iter()
            .all(|a| a["archived_at"].is_string())
    );
}

#[test]
fn ac18_adopting_the_handmade_brigade_writes_nothing_and_keeps_unowned_fields() {
    let world = World::new();
    world.multica.with_state(|state| {
        let statuses = state["statuses"].as_array_mut().unwrap();
        for key in [
            "spec_ready",
            "design_review",
            "in_dev",
            "infra",
            "test_suite",
            "integration",
            "qa",
            "security_review",
            "ready_for_human",
        ] {
            statuses.push(json!({"key": key, "name": key, "category": "started"}));
        }
        let agents: Vec<Value> = ROLES
            .iter()
            .enumerate()
            .map(|(i, role)| {
                json!({
                    "id": uuid(10 + i as u32), "name": format!("Hand {role}"),
                    "description": "by hand", "instructions": "by hand", "runtime_id": RUNTIME,
                    "archived_at": null, "model": "opus",
                    "custom_env": {"CLAUDE_CODE_OAUTH_TOKEN": "keep-me"}
                })
            })
            .collect();
        state["agents"] = json!(agents);
        state["workflows"] = json!([{
            "id": uuid(20), "name": "Fogón brigade (fogon)", "description": "by hand",
            "is_default": false, "steps": []
        }]);
        state["projects"] = json!([{
            "id": uuid(30), "title": "fogon", "workflow_id": uuid(20), "archived_at": null
        }]);
        state["workspace"]["repos"] = json!([
            {"url": "https://github.com/fogondev/fogon", "extra": 1},
            {"url": "https://github.com/fogondev/other"},
            {"url": "https://github.com/fogondev/brigade-memory"}
        ]);
        let resources: Vec<Value> = ["fogon", "other"]
            .iter()
            .enumerate()
            .map(|(i, name)| {
                json!({
                    "id": uuid(40 + i as u32), "resource_type": "github_repo",
                    "resource_ref": {"url": format!("https://github.com/fogondev/{name}")}
                })
            })
            .collect();
        state["resources"] = json!({ uuid(30): resources });
    });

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
    // The hand-made catalog lacks only the status the v1 brigade added (D91).
    let creates: Vec<&str> = plan
        .stdout
        .lines()
        .filter(|l| l.contains("+ create"))
        .collect();
    assert_eq!(creates.len(), 1, "{creates:?}");
    assert!(creates[0].contains("qa_review"), "{creates:?}");
    assert!(!plan.stdout.contains("DELETES"), "{}", plan.stdout);
    assert!(
        plan.stdout.contains("~ update chief-of-staff"),
        "{}",
        plan.stdout
    );

    let run = world.apply(&fingerprint, false);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let state = world.multica_state();
    for agent in list(&state, "agents") {
        // The model is owned by the role since D89 (`defaults.model`); the other fields survive.
        let model = if ["architect", "ciso"].contains(&agent["name"].as_str().unwrap_or_default()) {
            "opus"
        } else {
            "sonnet"
        };
        assert_eq!(agent["model"], model, "{agent}");
        assert_eq!(agent["custom_env"]["CLAUDE_CODE_OAUTH_TOKEN"], "keep-me");
        assert_ne!(agent["instructions"], "by hand");
    }
    assert_eq!(
        state["workspace"]["repos"][0]["extra"], 1,
        "registry entries come back as received"
    );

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
    world.multica.with_state(|state| {
        state["projects"] = json!([{
            "id": uuid(31), "title": "fogon", "workflow_id": null, "archived_at": null
        }]);
    });
    let run = world.apply(&fingerprint, false);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("the plan is blocked"), "{}", run.stderr);
    assert!(run.stderr.contains("adopt it with"), "{}", run.stderr);
    assert_eq!(world.writes(), Vec::<String>::new());
}
