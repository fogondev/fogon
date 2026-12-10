//! `fogon` end to end: the real binary against the Multica emulator, as a person runs it. The
//! example `factory.yaml` reads only `FOGON_EMULATOR_*` variables and every child gets a cleared
//! environment, so none of these tests can reach a real Multica. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::Value;

const TOKEN: &str = "mul_placeholder_token";
const SENTINEL: &str = "sentinel_real_token_do_not_leak";
const ROLES: [(&str, &str); 6] = [
    ("qa", "0f"),
    ("chief-of-staff", "0a"),
    ("architect", "0b"),
    ("developer", "0c"),
    ("devops", "0d"),
    ("ciso", "0e"),
];
const PROJECT: &str = "00000000-0000-4000-8000-00000000001e";

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fogon-multica-emulator/examples")
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// An emulator started from the example seed, a temporary `HOME` and a temporary state file.
struct World {
    emulator: Emulator,
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let seed = Seed::from_file(&examples().join("handmade-brigade.json")).unwrap();
        Self {
            emulator: Emulator::start(seed).unwrap(),
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// `fogon <args>` with a cleared environment: only `PATH`, `HOME` and the emulator's variables.
    fn fogon(&self, args: &[&str]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .current_dir(self.dir.path())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.dir.path())
            .env("FOGON_EMULATOR_URL", self.emulator.url())
            .env("FOGON_EMULATOR_TOKEN", TOKEN)
            .env("FOGON_EMULATOR_WORKSPACE", "fogondev")
            .args(args)
            .arg("--config")
            .arg(examples().join("factory.yaml"))
            .arg("--state")
            .arg(self.dir.path().join("state.db"));
        let run = finish(&mut command);
        assert!(
            !run.stdout.contains(TOKEN) && !run.stderr.contains(TOKEN),
            "the token leaked"
        );
        run
    }

    /// The log of what the emulator served.
    fn log(&self) -> Value {
        self.emulator.log()
    }
}

fn finish(command: &mut Command) -> Run {
    let output = command.output().expect("the command runs");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn say(run: &Run) -> String {
    format!("{}{}", run.stdout, run.stderr)
}

#[test]
fn ac15_doctor_reaches_the_emulator_and_reports_its_version() {
    let world = World::new();
    let run = world.fogon(&["doctor"]);
    assert_eq!(run.code, Some(0), "{}", say(&run));
    assert!(run.stdout.contains("127.0.0.1:"), "{}", run.stdout);
    assert!(run.stdout.contains("version 0.11.1"), "{}", run.stdout);
}

#[test]
fn ac16_adopting_the_handmade_brigade_only_reads() {
    let world = World::new();
    for (role, id) in ROLES {
        let id = format!("00000000-0000-4000-8000-0000000000{id}");
        let run = world.fogon(&["adopt", "agent", role, &id]);
        assert_eq!(run.code, Some(0), "{}", say(&run));
    }
    let run = world.fogon(&["adopt", "project", "fogon", PROJECT]);
    assert_eq!(run.code, Some(0), "{}", say(&run));
    assert!(run.stdout.contains("and its workflow"), "{}", run.stdout);
    let log = world.log();
    let requests = log["requests"].as_array().unwrap();
    assert!(requests.len() > 5, "the commands must have read something");
    assert!(
        requests.iter().all(|r| r["method"] == "GET"),
        "{requests:?}"
    );
    assert_eq!(log["unexpected"], serde_json::json!([]));
}

#[test]
fn ac17_the_plan_after_adopting_has_updates_and_changes_nothing() {
    let world = World::new();
    for (role, id) in ROLES {
        let id = format!("00000000-0000-4000-8000-0000000000{id}");
        assert_eq!(world.fogon(&["adopt", "agent", role, &id]).code, Some(0));
    }
    assert_eq!(
        world.fogon(&["adopt", "project", "fogon", PROJECT]).code,
        Some(0)
    );
    let before = world.emulator.state();
    let run = world.fogon(&["sync"]);
    assert_eq!(run.code, Some(0), "{}", say(&run));
    assert!(
        run.stdout.contains("~ update chief-of-staff"),
        "{}",
        run.stdout
    );
    // The hand-made catalog lacks only the status the v1 brigade added (D91).
    let creates: Vec<&str> = run
        .stdout
        .lines()
        .filter(|l| l.contains("+ create"))
        .collect();
    assert_eq!(creates.len(), 1, "{creates:?}");
    assert!(creates[0].contains("qa_review"), "{creates:?}");
    assert!(!run.stdout.contains("DELETES"), "{}", run.stdout);
    assert!(run.stdout.contains("Plan fingerprint: "), "{}", run.stdout);
    let log = world.log();
    assert!(
        log["requests"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["method"] == "GET")
    );
    assert_eq!(log["unexpected"], serde_json::json!([]));
    assert_eq!(world.emulator.state(), before, "a plan changes nothing");
}

#[test]
fn ac18_ac19_apply_changes_multica_and_the_next_sync_finds_nothing_to_do() {
    let world = World::new();
    for (role, id) in ROLES {
        let id = format!("00000000-0000-4000-8000-0000000000{id}");
        assert_eq!(world.fogon(&["adopt", "agent", role, &id]).code, Some(0));
    }
    assert_eq!(
        world.fogon(&["adopt", "project", "fogon", PROJECT]).code,
        Some(0)
    );
    let plan = world.fogon(&["sync"]);
    assert_eq!(plan.code, Some(0), "{}", say(&plan));
    let fingerprint = plan
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("Apply it with: fogon sync --apply "))
        .expect("the plan prints its fingerprint")
        .trim();

    let applied = world.fogon(&["sync", "--apply", fingerprint]);
    assert_eq!(applied.code, Some(0), "{}", say(&applied));
    let state = world.emulator.state();
    for agent in state["agents"].as_array().unwrap() {
        assert_ne!(agent["instructions"], "by hand", "{agent}");
        // The model is owned by the role since D89 (`defaults.model`); the other fields survive.
        let model = if ["architect", "ciso"].contains(&agent["name"].as_str().unwrap_or_default()) {
            "opus"
        } else {
            "sonnet"
        };
        assert_eq!(agent["model"], model, "{agent}");
        assert_eq!(agent["custom_env"]["EXAMPLE_PLACEHOLDER"], "keep-me");
    }
    let steps = state["workflows"][0]["steps"].as_array().unwrap();
    assert!(!steps.is_empty(), "the workflow carries the rendered steps");

    let again = world.fogon(&["sync"]);
    assert_eq!(again.code, Some(0), "{}", say(&again));
    assert!(
        again
            .stdout
            .contains("No changes. Multica matches factory.yaml."),
        "{}",
        again.stdout
    );
    assert_eq!(world.log()["unexpected"], serde_json::json!([]));
}

/// A listener that records whether anybody connected to it.
struct Tripwire {
    listener: TcpListener,
}

impl Tripwire {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        Self { listener }
    }

    fn url(&self) -> String {
        format!("http://{}", self.listener.local_addr().unwrap())
    }

    fn was_contacted(&self) -> bool {
        self.listener.accept().is_ok()
    }
}

#[test]
fn ac23_the_example_never_reads_the_real_multica_variables_and_fails_closed() {
    let factory = examples().join("factory.yaml");
    let text = std::fs::read_to_string(&factory).unwrap();
    assert!(
        !text.contains("MULTICA_"),
        "the example must not read a MULTICA_* variable"
    );

    let tripwire = Tripwire::new();
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .current_dir(home.path())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home.path())
        .env("MULTICA_URL", tripwire.url())
        .env("MULTICA_API_TOKEN", SENTINEL)
        .env("MULTICA_WORKSPACE", "fogondev")
        .arg("doctor")
        .arg("--config")
        .arg(&factory);
    let run = finish(&mut command);
    assert_eq!(run.code, Some(1), "{}", say(&run));
    for name in [
        "FOGON_EMULATOR_URL",
        "FOGON_EMULATOR_TOKEN",
        "FOGON_EMULATOR_WORKSPACE",
    ] {
        assert!(run.stderr.contains(name), "{}", run.stderr);
    }
    assert!(!tripwire.was_contacted(), "the real Multica was contacted");
    assert!(!say(&run).contains(SENTINEL));
}

/// The emulator binary is built next to `fogon` by `cargo test --workspace`.
fn emulator_binary() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_fogon")).with_file_name("fogon-multica-emulator");
    assert!(
        path.exists(),
        "build the workspace first (cargo test --workspace): {} is missing",
        path.display()
    );
    path
}

#[test]
fn ac24_the_demo_script_stays_inside_its_sandbox_in_a_hostile_environment() {
    let tripwire = Tripwire::new();
    let scratch = tempfile::tempdir().unwrap();
    let state_file = scratch.path().join("real-state.db");
    let work = scratch.path().join("tmp");
    std::fs::create_dir(&work).unwrap();
    let mut command = Command::new("sh");
    command
        .arg(examples().join("demo.sh"))
        .current_dir(scratch.path())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("TMPDIR", &work)
        .env("FOGON_BIN", env!("CARGO_BIN_EXE_fogon"))
        .env("FOGON_EMULATOR_BIN", emulator_binary())
        .env("MULTICA_URL", tripwire.url())
        .env("MULTICA_API_TOKEN", SENTINEL)
        .env("MULTICA_WORKSPACE", "fogondev")
        .env("FOGON_STATE_PATH", &state_file);
    let run = finish(&mut command);
    assert_eq!(run.code, Some(0), "{}", say(&run));

    // Each command is shown before its output, and the transcript ends with the plan.
    let commands: Vec<&str> = run
        .stdout
        .lines()
        .filter(|l| l.starts_with("$ fogon "))
        .collect();
    assert_eq!(commands.len(), 13, "{}", run.stdout);
    assert_eq!(commands[0], "$ fogon doctor");
    assert_eq!(commands[8], "$ fogon sync");
    assert!(
        commands[9].starts_with("$ fogon sync --apply "),
        "{commands:?}"
    );
    assert_eq!(commands[10], "$ fogon sync");
    assert_eq!(
        commands[11],
        "$ fogon stats --since 2026-01-01 --until 2026-02-01"
    );
    assert_eq!(
        commands[12],
        "$ fogon stats --since 2026-01-01 --until 2026-02-01 --json"
    );
    // With nothing to do `fogon sync` prints no fingerprint, so "No changes" is its last line,
    // right before the two `fogon stats` commands.
    let (_, after_sync) = run.stdout.rsplit_once("$ fogon sync\n").unwrap();
    let (finale, stats) = after_sync.split_once("$ fogon stats").unwrap();
    assert!(stats.contains("By stage"), "{stats}");
    assert!(stats.contains("\"schema\":\"fogon.stats/v1\""), "{stats}");
    assert!(
        !stats.contains("warning:"),
        "the adapter skipped an entry: {stats}"
    );
    let mut tail = finale.lines().filter(|l| !l.is_empty()).rev();
    assert!(!finale.contains("Plan fingerprint"), "{finale}");
    assert_eq!(
        tail.next().unwrap(),
        "No changes. Multica matches factory.yaml.",
        "{finale}"
    );
    assert!(!run.stdout.contains(TOKEN) && !run.stderr.contains(TOKEN));

    assert!(!tripwire.was_contacted(), "the real Multica was contacted");
    assert!(!say(&run).contains(SENTINEL));
    assert!(!state_file.exists(), "FOGON_STATE_PATH must not be touched");

    // Afterwards the emulator is gone and so is the script's temporary directory.
    let header = run.stdout.lines().next().unwrap();
    let url = header
        .strip_prefix("# emulator: http://")
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    assert!(url.starts_with("127.0.0.1:"), "{header}");
    assert!(
        TcpStream::connect(url).is_err(),
        "the emulator still listens"
    );
    assert_eq!(
        std::fs::read_dir(&work).unwrap().count(),
        0,
        "the temporary directory is left behind"
    );
}

#[test]
fn e9_stats_reads_stage_times_gates_and_human_wait_from_the_emulator() {
    let world = World::new();
    for (role, id) in ROLES {
        let id = format!("00000000-0000-4000-8000-0000000000{id}");
        assert_eq!(world.fogon(&["adopt", "agent", role, &id]).code, Some(0));
    }
    assert_eq!(
        world.fogon(&["adopt", "project", "fogon", PROJECT]).code,
        Some(0)
    );
    // The seed's history is the hand-made brigade's; stats reads the stages of the shipped v1
    // workflow, so the history is told in its statuses: `qa_review` is the gate, `in_dev` its back.
    world.emulator.with_state(|state| {
        let renamed = state["timelines"]
            .to_string()
            .replace("spec_ready", "in_dev")
            .replace("design_review", "qa_review")
            .replace("security_review", "qa_review");
        state["timelines"] = serde_json::from_str(&renamed).unwrap();
    });
    let run = world.fogon(&[
        "stats",
        "--since",
        "2026-01-01",
        "--until",
        "2026-02-01",
        "--json",
    ]);
    assert_eq!(run.code, Some(0), "{}", say(&run));
    assert!(!run.stderr.contains("warning:"), "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).expect("JSON on stdout");
    let stages = report["by_stage"].as_array().unwrap();
    assert!(stages.len() > 3, "{stages:?}");
    let rejected = |name: &str| {
        stages
            .iter()
            .find(|s| s["stage"] == name)
            .map(|s| s["rejections"].clone())
    };
    // FOGO-1 went back twice and FOGO-2 once from `qa_review` to `in_dev`.
    assert_eq!(rejected("qa_review"), Some(serde_json::json!(3)));
    assert_eq!(report["human_wait"]["stage"], "ready_for_human");
    assert!(report["human_wait"]["issues"].as_u64().unwrap() >= 1);
    assert_eq!(
        report["incomplete_timelines"],
        serde_json::json!(["FOGO-3"])
    );
    assert_eq!(report["collection"]["status_changes_added"], 16);
    assert_eq!(world.log()["unexpected"], serde_json::json!([]));
}
