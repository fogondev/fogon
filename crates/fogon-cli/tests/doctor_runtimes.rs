//! `fogon doctor` and the runtimes of `factory.yaml`: the real binary, a temporary
//! `factory.yaml` and state file, and the Multica emulator (D48). Never a real Multica, and never
//! the system keychain: every run uses the directory-backed test keychain (`test-credential-store`).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::PathBuf;
use std::process::Command;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const RUNTIME: &str = "00000000-0000-4000-8000-0000000000a1";
const DAEMON: &str = "00000000-0000-4000-8000-0000000000d1";
const SKIPPED: &str = "host checks: skipped (run 'fogon doctor --host <runtime>' on the runtime's machine as the agents' user)";
const NOT_IN_STATE: &str = "not in the state yet (fogon sync --apply or fogon adopt runtime)";

fn claude(id: &str, daemon: &str, name: &str, status: &str) -> Value {
    json!({
        "id": id, "daemon_id": daemon, "name": name, "custom_name": null,
        "provider": "claude", "runtime_mode": "local", "status": status
    })
}

struct World {
    multica: Emulator,
    dir: tempfile::TempDir,
    keychain: tempfile::TempDir,
}

/// The stderr of a run without the test keychain's warning line, which every command but
/// `--help` prints first.
fn without_keychain_warning(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| !line.starts_with("warning: using the test keychain"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl World {
    fn new() -> Self {
        let seed = json!({
            "token": TOKEN,
            "workspace": {"id": "00000000-0000-4000-8000-000000000001", "name": "Fogón dev", "slug": WORKSPACE, "role": "owner", "repos": []},
            "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}],
            "runtimes": [claude(RUNTIME, DAEMON, "Claude (m1)", "online")]
        });
        let seed = Seed::from_json(&seed.to_string()).expect("the seed is valid");
        let world = Self {
            multica: Emulator::start(seed).expect("the emulator starts"),
            dir: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
        };
        std::fs::write(
            world.dir.path().join("factory.yaml"),
            "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n    runtime: local\nprojects:\n  - name: kitchen\n    repos:\n      - url: https://github.com/acme/kitchen\n        home: true\n    agent_profile: frontier\n",
        )
        .unwrap();
        world
    }

    fn state_path(&self) -> PathBuf {
        self.dir.path().join("state.db")
    }

    fn fogon(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .env("FOGON_DOCKER", "/nonexistent/docker")
            .env("FOGON_TEST_CREDENTIAL_STORE", self.keychain.path())
            .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
            .current_dir(self.dir.path())
            .args(args)
            .args([
                "--config",
                self.dir.path().join("factory.yaml").to_str().unwrap(),
            ])
            .args(["--state", self.state_path().to_str().unwrap()])
            .env("MULTICA_URL", self.multica.url())
            .env("MULTICA_API_TOKEN", TOKEN)
            .env("MULTICA_WORKSPACE", WORKSPACE)
            .output()
            .expect("the binary runs");
        let run = Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: without_keychain_warning(&output.stderr),
        };
        assert!(!run.stdout.contains(TOKEN) && !run.stderr.contains(TOKEN));
        assert_eq!(self.multica.log()["unexpected"], json!([]));
        run
    }

    fn adopt(&self) {
        let run = self.fogon(&["adopt", "runtime", "local", DAEMON]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
    }

    /// The `method path` of every request Multica got.
    fn requests(&self) -> Vec<String> {
        self.multica.log()["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                format!(
                    "{} {}",
                    r["method"].as_str().unwrap(),
                    r["path"].as_str().unwrap()
                )
            })
            .collect()
    }

    fn change_runtimes(&self, runtimes: Vec<Value>) {
        self.multica
            .with_state(|state| state["runtimes"] = Value::Array(runtimes));
    }
}

fn runtime_lines(run: &Run) -> Vec<&str> {
    run.stdout
        .lines()
        .filter(|l| l.contains("runtime local"))
        .collect()
}

#[test]
fn a_runtime_the_state_maps_to_its_online_daemon_passes() {
    let world = World::new();
    world.adopt();
    let run = world.fogon(&["doctor"]);

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(
        runtime_lines(&run),
        ["ok   runtime local (claude-code): \"Claude (m1)\", online, daemon 00000000-…"]
    );
    assert_eq!(run.stdout.lines().rev().nth(3), Some(SKIPPED));
}

#[test]
fn without_a_state_file_it_says_so_and_creates_nothing() {
    let world = World::new();
    let run = world.fogon(&["doctor"]);

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(
        runtime_lines(&run),
        [format!(
            "ok   runtime local (claude-code): \"Claude (m1)\", online, daemon 00000000-…, {NOT_IN_STATE}"
        )]
    );
    assert!(!world.state_path().exists(), "doctor created the state");
    assert_eq!(
        world.dir.path().read_dir().unwrap().count(),
        1,
        "only factory.yaml"
    );
}

#[test]
fn it_only_reads_from_multica() {
    let world = World::new();
    world.fogon(&["doctor"]);

    assert_eq!(
        world.requests(),
        [
            "GET /api/workspaces",
            "GET /api/config",
            "GET /api/runtimes"
        ]
    );
}

#[test]
fn every_failing_resolution_fails_the_run_and_the_other_lines_still_print() {
    let world = World::new();
    world.adopt();
    let cases: [(Vec<Value>, &str); 4] = [
        (vec![], "no claude-code runtime on machine m1 in Multica"),
        (
            vec![
                claude(RUNTIME, DAEMON, "Claude (m1)", "online"),
                claude(
                    "00000000-0000-4000-8000-0000000000a2",
                    "d2",
                    "Alt Claude (m1)",
                    "online",
                ),
            ],
            "matches more than one claude-code runtime on machine m1",
        ),
        (
            vec![claude(
                RUNTIME,
                "00000000-0000-4000-8000-0000000000d9",
                "Claude (m1)",
                "online",
            )],
            "now resolves to another machine (daemon 00000000-0000-4000-8000-0000000000d1 → 00000000-0000-4000-8000-0000000000d9)",
        ),
        (
            vec![claude(RUNTIME, DAEMON, "Claude (m1)", "offline")],
            "\"Claude (m1)\" is offline; its agents will not run until the daemon is back",
        ),
    ];
    for (runtimes, expected) in cases {
        world.change_runtimes(runtimes);
        let run = world.fogon(&["doctor"]);
        assert_eq!(run.code, Some(1), "{expected}: {}", run.stdout);
        assert!(
            runtime_lines(&run)[0].starts_with("FAIL runtime local (claude-code): ")
                && runtime_lines(&run)[0].contains(expected),
            "{expected}: {}",
            run.stdout
        );
        assert!(run.stdout.contains("ok   orchestrator connection"));
        assert_eq!(run.stdout.lines().rev().nth(3), Some(SKIPPED));
    }
}

#[test]
fn an_invalid_state_file_fails_but_the_runtimes_are_still_checked() {
    let world = World::new();
    std::fs::write(world.state_path(), "this is not a database, at all, no").unwrap();
    let run = world.fogon(&["doctor"]);

    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert!(run.stdout.contains("FAIL state: "), "{}", run.stdout);
    assert!(
        runtime_lines(&run)[0].starts_with("ok   runtime local (claude-code)")
            && runtime_lines(&run)[0].ends_with(NOT_IN_STATE),
        "{}",
        run.stdout
    );
    assert_eq!(
        std::fs::read(world.state_path()).unwrap(),
        b"this is not a database, at all, no"
    );
}

#[test]
fn when_the_connection_fails_no_runtime_line_is_printed_and_none_is_requested() {
    let world = World::new();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .env("FOGON_DOCKER", "/nonexistent/docker")
        .env("FOGON_TEST_CREDENTIAL_STORE", world.keychain.path())
        .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
        .current_dir(world.dir.path())
        .args([
            "doctor",
            "--config",
            world.dir.path().join("factory.yaml").to_str().unwrap(),
        ])
        .args(["--state", world.state_path().to_str().unwrap()])
        .env("MULTICA_URL", world.multica.url())
        .env("MULTICA_API_TOKEN", "wrong-token")
        .env("MULTICA_WORKSPACE", WORKSPACE)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(output.status.code(), Some(1));
    assert!(stdout.contains("FAIL orchestrator connection"), "{stdout}");
    assert!(!stdout.contains("runtime local"), "{stdout}");
    assert!(!world.requests().iter().any(|r| r.contains("/api/runtimes")));
    assert_eq!(stdout.lines().rev().nth(3), Some(SKIPPED));
}
