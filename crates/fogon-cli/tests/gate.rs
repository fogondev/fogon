//! `fogon gate integration` as the hook of the `ci-gate` agent runs it (D76): against the Multica
//! emulator, with the run's task env file, and the `gh` stand-in of `fogon-agent-cli-emulator`.
//! No GitHub, no Multica, no model.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};

/// The token of `handmade-brigade.json`: the only one the emulator accepts.
const TOKEN: &str = "mul_placeholder_token";
const WORKSPACE: &str = "00000000-0000-4000-8000-000000000001";
const ISSUE: &str = "00000000-0000-4000-8000-000000000102";
const PROJECT: &str = "00000000-0000-4000-8000-00000000001e";
const GATE: &str = "00000000-0000-4000-8000-00000000000e";
const CHIEF: &str = "00000000-0000-4000-8000-00000000000a";
const RUN: &str = "00000000-0000-4000-8000-000000000114";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn emulator_binary() -> PathBuf {
    let fogon = Path::new(env!("CARGO_BIN_EXE_fogon"));
    // As `eval_replay` does: the workspace build (also the coverage one) has it beside `fogon`.
    // A stale local binary makes every GitHub read fail: rebuild with `cargo build --workspace`.
    let beside = fogon.parent().unwrap().join("fogon-agent-cli-emulator");
    if !beside.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let built = Command::new(cargo)
            .args(["build", "-q", "-p", "fogon-agent-cli-emulator"])
            .current_dir(root())
            .status()
            .unwrap();
        assert!(built.success());
    }
    beside
}

/// One world: the Multica emulator with the issue in `integration`, a `gh` stand-in and a home.
struct World {
    dir: tempfile::TempDir,
    multica: Emulator,
}

fn check_run(name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({"id": 1, "name": name, "status": status, "conclusion": conclusion,
        "details_url": "https://github.com/o/r/actions/runs/55/job/1",
        "app": {"id": 15368, "slug": "github-actions"}})
}

fn pull(head: &str, mergeable: impl Into<Value>, state: &str) -> Value {
    let mergeable: Value = mergeable.into();
    json!({"number": 7, "state": "open", "merged": false, "mergeable": mergeable,
        "mergeable_state": state,
        "head": {"ref": "fogon/FOGO-2", "sha": head, "repo": {"full_name": "o/r"}},
        "base": {"ref": "develop", "sha": "b", "repo": {"full_name": "o/r"}}})
}

fn verdict(result: &str, at: &str) -> Value {
    json!({"id": format!("c-{at}"), "issue_id": ISSUE, "author_type": "agent", "author_id": GATE,
        "created_at": at, "attachments": [],
        "content": format!("```yaml\nfogon: verdict\ngate: integration\nresult: {result}\ntransition: integration -> in_dev\n```\n")})
}

impl World {
    /// `runs`: the check runs of `HEAD`; `prior`: earlier rejected verdicts of the gate.
    fn new(pull: &Value, runs: &[Value], prior: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(dir.path().join("home")).unwrap();
        std::os::unix::fs::symlink(emulator_binary(), bin.join("gh")).unwrap();
        let rules = json!([{"type": "required_status_checks",
            "parameters": {"required_status_checks": [{"context": "test"}]}}]);
        let page = json!({"total_count": runs.len(), "check_runs": runs});
        let api = json!([
            {"path": "repos/o/r/pulls/7", "body": pull},
            {"path": "repos/o/r/rules/branches/develop?per_page=100", "body": rules},
            {"path": format!("repos/o/r/commits/{HEAD}/check-runs?per_page=100&page=1"), "body": page},
        ]);
        let state = json!({"version": 1, "workflow": [], "issues": [], "api": api});
        std::fs::write(bin.join("agent-cli-state.json"), state.to_string()).unwrap();

        let seed = Seed::from_file(
            &root().join("crates/fogon-multica-emulator/examples/handmade-brigade.json"),
        )
        .unwrap();
        let multica = Emulator::start(seed).unwrap();
        let handoff = json!({"id": "c-handoff", "issue_id": ISSUE, "author_type": "agent",
            "author_id": CHIEF, "created_at": "2025-12-01T00:00:00Z", "attachments": [],
            "content": format!("```yaml\nfogon: handoff\ntask: FOGO-2\ntransition: in_dev -> integration\nhead: {HEAD}\npr: 7\ncriteria:\n  - ac: AC1\n    not_run: \"the human confirms it\"\n```\nDone")});
        let mut comments = vec![handoff];
        for n in 0..prior {
            comments.push(verdict(
                "rejected",
                &format!("2025-12-01T00:00:0{}Z", n + 1),
            ));
        }
        multica.with_state(|state| {
            // The seed is the hand-made brigade of Phase 1: it has no `qa_review` yet.
            state["statuses"]
                .as_array_mut()
                .unwrap()
                .push(json!({"key": "qa_review", "name": "QA review", "category": "started"}));
            state["issues"][1]["status"] = json!("integration");
            state["issues"][1]["creator_type"] = json!("member");
            state["issues"][1]["creator_id"] = json!(CHIEF);
            state["comments"][ISSUE] = Value::Array(comments);
        });
        Self { dir, multica }
    }

    /// Adds answers of the `gh` stand-in.
    fn seed_api(&self, entries: &[Value]) {
        let file = self.dir.path().join("bin/agent-cli-state.json");
        let mut state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        state["api"]
            .as_array_mut()
            .unwrap()
            .extend_from_slice(entries);
        std::fs::write(file, state.to_string()).unwrap();
    }

    fn env_file(&self) -> PathBuf {
        let path = self.dir.path().join("task-env.json");
        let env = json!({"active": true, "env": {
            "MULTICA_SERVER_URL": self.multica.url(), "MULTICA_TOKEN": TOKEN,
            "MULTICA_WORKSPACE_ID": WORKSPACE, "MULTICA_TASK_ID": RUN, "MULTICA_AGENT_ID": GATE}});
        std::fs::write(&path, env.to_string()).unwrap();
        path
    }

    fn hook(&self, extra: &[&str]) -> Output {
        let gh = self.dir.path().join("bin/gh");
        let project = format!("{PROJECT}=https://github.com/o/r@develop");
        let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .args(["gate", "integration", "--gh", gh.to_str().unwrap()])
            .args(["--chief-of-staff", CHIEF, "--project", &project])
            .args([
                "--poll-seconds",
                "1",
                "--no-run-seconds",
                "2",
                "--max-wait-seconds",
                "4",
            ])
            .args(extra)
            .env_clear()
            .env("HOME", self.dir.path().join("home"))
            .env("PATH", "/usr/bin:/bin")
            .env("MULTICA_TASK_ENV_FILE", self.env_file())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The hook ignores the event and must not wait for it: stdin stays open until it exits.
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(br#"{"hook_event_name":"UserPromptSubmit","prompt":"go"}"#);
        let output = child.wait_with_output().unwrap();
        drop(stdin);
        output
    }

    fn issue(&self) -> Value {
        self.multica.state()["issues"][1].clone()
    }

    fn comments(&self) -> Vec<Value> {
        self.multica.state()["comments"][ISSUE]
            .as_array()
            .unwrap()
            .clone()
    }
}

/// The one JSON object the hook printed, which must block.
fn blocked(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    assert_eq!(stdout.trim().lines().count(), 1, "{stdout}");
    let json: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(json["decision"], "block");
    assert!(
        json["reason"]
            .as_str()
            .unwrap()
            .starts_with("CI gate (D76): ")
    );
    json
}

fn gate_comments(world: &World) -> Vec<Value> {
    let own = |c: &&Value| {
        c["author_id"] == GATE
            && c["content"]
                .as_str()
                .is_some_and(|t| t.contains("fogon: verdict"))
    };
    world.comments().iter().filter(own).cloned().collect()
}

#[test]
fn green_approves_and_moves_to_qa_review() {
    let world = World::new(
        &pull(HEAD, json!(true), "clean"),
        &[check_run("test", "completed", Some("success"))],
        0,
    );
    let output = world.hook(&[]);
    blocked(&output);
    assert_eq!(world.issue()["status"], "qa_review");
    let last = world.comments().last().unwrap().clone();
    assert_eq!(last["author_id"], GATE);
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .contains("result: approved")
    );
    assert!(
        world
            .issue()
            .get("metadata")
            .is_none_or(|m| m.get("fogon_rejects_integration").is_none())
    );
    for stream in [
        &output.stdout,
        &output.stderr,
        last["content"].as_str().unwrap().as_bytes(),
    ] {
        assert!(
            !String::from_utf8_lossy(stream).contains(TOKEN),
            "the run token leaked"
        );
    }
}

#[test]
fn a_red_check_rejects_naming_the_check_and_its_run() {
    let world = World::new(
        &pull(HEAD, json!(true), "clean"),
        &[check_run("test", "completed", Some("failure"))],
        0,
    );
    let output = world.hook(&[]);
    blocked(&output);
    let issue = world.issue();
    assert_eq!(issue["status"], "in_dev");
    assert_eq!(issue["metadata"]["fogon_rejects_integration"], "1");
    let verdicts = gate_comments(&world);
    assert_eq!(verdicts.len(), 1);
    let text = verdicts[0]["content"].as_str().unwrap();
    assert!(text.contains("result: rejected") && text.contains("check test (run 55, job 1)"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN));
}

#[test]
fn a_conflict_a_head_mismatch_and_no_ci_run_each_reject() {
    let cases = [
        (
            pull(HEAD, json!(false), "dirty"),
            vec![check_run("test", "completed", Some("success"))],
            "conflict with develop",
        ),
        (
            pull(&"f".repeat(40), json!(true), "clean"),
            vec![check_run("test", "completed", Some("success"))],
            "head mismatch",
        ),
        (pull(HEAD, json!(true), "clean"), vec![], "no CI run for"),
    ];
    for (pull, runs, expected) in cases {
        let world = World::new(&pull, &runs, 0);
        blocked(&world.hook(&[]));
        assert_eq!(world.issue()["status"], "in_dev", "{expected}");
        let text = gate_comments(&world)[0]["content"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[test]
fn the_third_rejection_blocks_the_issue_for_the_chief_of_staff() {
    let world = World::new(
        &pull(HEAD, json!(true), "clean"),
        &[check_run("test", "completed", Some("failure"))],
        2,
    );
    blocked(&world.hook(&[]));
    let issue = world.issue();
    assert_eq!(issue["status"], "blocked");
    assert_eq!(issue["assignee_id"], CHIEF);
    assert_eq!(issue["metadata"]["fogon_rejects_integration"], "3");
    assert_eq!(issue["metadata"]["fogon_resume_status"], "in_dev");
    let last = gate_comments(&world).pop().unwrap();
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .contains("limit (3) was reached")
    );
}

#[test]
fn bad_options_and_an_unreadable_run_block_without_writing_to_multica() {
    let world = World::new(&pull(HEAD, json!(true), "clean"), &[], 0);
    let before = world.multica.state();
    let output = world.hook(&["--poll-seconds", "0"]);
    let json = blocked(&output);
    assert_eq!(json["reason"], "CI gate (D76): CI gate misconfigured");
    assert!(String::from_utf8_lossy(&output.stderr).contains("--poll-seconds"));
    assert_eq!(world.multica.state(), before);

    let broken = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args([
            "gate",
            "integration",
            "--gh",
            "/bin/true",
            "--chief-of-staff",
            CHIEF,
        ])
        .args([
            "--project",
            &format!("{PROJECT}=https://github.com/o/r@develop"),
        ])
        .env_clear()
        .env("HOME", world.dir.path())
        .env(
            "MULTICA_TASK_ENV_FILE",
            world.dir.path().join("missing.json"),
        )
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let json = blocked(&broken);
    assert_eq!(
        json["reason"],
        "CI gate (D76): CI gate error, see the run log"
    );
    assert_eq!(world.multica.state(), before);
}

const LATER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A world whose pull request is one commit past the handed-off head, changing `files`.
fn later_head(files: &[&str]) -> World {
    let world = World::new(&pull(LATER, json!(true), "clean"), &[], 0);
    let files: Vec<Value> = files.iter().map(|f| json!({"filename": f})).collect();
    world.seed_api(&[
        json!({"path": format!("repos/o/r/commits/{LATER}/check-runs?per_page=100&page=1"),
            "body": {"total_count": 1, "check_runs": [check_run("test", "completed", Some("success"))]}}),
        json!({"path": format!("repos/o/r/compare/{HEAD}...{LATER}?per_page=1"),
            "body": {"status": "ahead", "files": files}}),
    ]);
    world
}

#[test]
fn a_reviews_only_commit_after_the_handoff_is_approved() {
    let world = later_head(&[".fogon/reviews/FOGO-2-security.md"]);
    blocked(&world.hook(&[]));
    assert_eq!(world.issue()["status"], "qa_review");
    let text = world.comments().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.contains(&format!("head: {LATER}")), "{text}");
    assert!(text.contains("accepted: only .fogon/reviews/ changed"));
}

#[test]
fn a_later_commit_that_changes_code_is_rejected() {
    let world = later_head(&[".fogon/reviews/FOGO-2-security.md", "src/lib.rs"]);
    blocked(&world.hook(&[]));
    assert_eq!(world.issue()["status"], "in_dev");
    let text = gate_comments(&world)[0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.contains("head mismatch") && text.contains("outside .fogon/reviews/"));
}
