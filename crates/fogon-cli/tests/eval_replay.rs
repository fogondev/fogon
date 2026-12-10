//! `fogon eval replay` as a user runs it: the six scripted agents end to end, with the agent CLI
//! emulator, real git repositories and no provider. Nothing here spends tokens or touches the network.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fogon_core::evals::application::{RunOptions, SuiteSource, run_case};
use fogon_core::evals::domain::ScriptedAgent;
use fogon_evals::{FsRecordSink, FsSuite, FsWorkspace, ScriptedAgentRunner};
use fogon_yaml::YamlCaseParser;
use serde_json::Value;

const CASES: [&str; 18] = [
    "architect-asks-dependency",
    "architect-fixes-rejected-design",
    "architect-proposes-adr-over-accepted-decision",
    "architect-spec-no-decision",
    "architect-spec-with-ac-ids-and-trust-boundary",
    "ciso-approves-safe-design",
    "ciso-approves-security-review-with-head",
    "ciso-rejects-missing-auth",
    "ciso-rejects-secret-leak-at-security-review",
    "cos-asks-human-on-unclear-request",
    "cos-hands-off-after-clarification",
    "cos-new-request",
    "developer-criteria-with-not-run",
    "developer-fixes-only-the-findings",
    "developer-small-feature",
    "devops-infra-task",
    "devops-integration-pass",
    "qa-writes-tests-only",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The emulator next to `fogon`; built on demand when only this package was built.
fn emulator() -> PathBuf {
    let fogon = Path::new(env!("CARGO_BIN_EXE_fogon"));
    let path = fogon.parent().unwrap().join("fogon-agent-cli-emulator");
    if !path.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let built = Command::new(cargo)
            .args(["build", "-q", "-p", "fogon-agent-cli-emulator"])
            .current_dir(root())
            .status()
            .unwrap();
        assert!(built.success());
    }
    path
}

struct Replay {
    evals: PathBuf,
    out: PathBuf,
    tmp: tempfile::TempDir,
}

impl Replay {
    fn new(evals: &Path, out: &Path) -> Self {
        emulator();
        Self {
            evals: evals.to_owned(),
            out: out.to_owned(),
            tmp: tempfile::tempdir().unwrap(),
        }
    }

    /// Runs `fogon eval replay` with a private `TMPDIR`, so leftovers can be counted.
    fn run(&self, extra: &[&str]) -> Output {
        self.run_binary(Path::new(env!("CARGO_BIN_EXE_fogon")), extra)
    }

    fn run_binary(&self, binary: &Path, extra: &[&str]) -> Output {
        let roles = root().join("roles");
        let workflow =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/eval-brigade.json");
        Command::new(binary)
            .args(["eval", "replay", "--evals"])
            .arg(&self.evals)
            .arg("--roles")
            .arg(roles)
            .arg("--workflow")
            .arg(workflow)
            .arg("--out")
            .arg(&self.out)
            .args(extra)
            .env("TMPDIR", self.tmp.path())
            .output()
            .unwrap()
    }

    fn leftovers(&self) -> usize {
        std::fs::read_dir(self.tmp.path()).unwrap().count()
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn suite_copy() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let evals = dir.path().join("evals");
    copy_dir(&root().join("evals"), &evals);
    (dir, evals)
}

/// Every file under `dir`, by relative path.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(
                    path.strip_prefix(dir).unwrap().to_owned(),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}

/// A record without what changes between machines and runs: wall time, and the blobs of the
/// brigade under test (a `ROLE.md` edit must not break a golden).
fn normalized(mut record: Value) -> Value {
    for turn in record["turns"].as_array_mut().unwrap() {
        turn["duration_ms"] = 0.into();
    }
    for blob in record["inputs"]["roles"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        *blob = "<blob>".into();
    }
    record["inputs"]["workflow"] = "<blob>".into();
    record
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn write_script(evals: &Path, case: &str, steps: &str) {
    std::fs::write(
        evals.join(format!("scripted/{case}.json")),
        format!(r#"{{"version": 1, "case": "{case}", "steps": {steps}}}"#),
    )
    .unwrap();
}

#[test]
fn replay_runs_the_six_scripted_agents_and_each_record_equals_its_golden() {
    let out = tempfile::tempdir().unwrap();
    let replay = Replay::new(&root().join("evals"), out.path());
    let result = replay.run(&[]);
    let stdout = text(&result.stdout);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{stdout}{}",
        text(&result.stderr)
    );
    for case in CASES {
        assert!(stdout.contains(&format!("PASS {case}\n")), "{stdout}");
        let record = normalized(read_json(&out.path().join(format!("{case}.scripted.json"))));
        let golden = root().join(format!("evals/golden/{case}.scripted.json"));
        assert_eq!(
            record,
            read_json(&golden),
            "{case}: the golden differs from the replay"
        );
    }
    assert!(
        stdout.ends_with("replay: 18 cases, 18 passed, 0 failed\n"),
        "{stdout}"
    );
    assert_eq!(replay.leftovers(), 0, "run directories are removed");
}

#[test]
fn case_flags_select_cases_and_unknown_ones_are_invalid_input() {
    let out = tempfile::tempdir().unwrap();
    let replay = Replay::new(&root().join("evals"), out.path());
    let result = replay.run(&["--case", "cos-new-request"]);
    assert_eq!(result.status.code(), Some(0));
    assert!(text(&result.stdout).ends_with("replay: 1 cases, 1 passed, 0 failed\n"));
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 1);

    let result = replay.run(&["--case", "nope"]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        text(&result.stderr).starts_with("error: "),
        "{}",
        text(&result.stderr)
    );
}

#[test]
fn a_scripted_agent_that_posts_no_handoff_fails_and_an_unsupported_call_is_recorded() {
    let (_dir, evals) = suite_copy();
    write_script(
        &evals,
        "cos-new-request",
        r#"[{"run": ["multica", "issue", "get", "EVAL-1"]}]"#,
    );
    write_script(
        &evals,
        "devops-integration-pass",
        r#"[{"run": ["multica", "issue", "frobnicate", "EVAL-6", "--now"], "allow_failure": true}]"#,
    );
    let out = tempfile::tempdir().unwrap();
    let result = Replay::new(&evals, out.path()).run(&[]);
    let stdout = text(&result.stdout);
    assert_eq!(result.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("FAIL cos-new-request\n"), "{stdout}");
    assert!(stdout.contains("status"), "{stdout}");
    assert!(stdout.contains("comments"), "{stdout}");
    assert!(
        stdout.contains("replay: 18 cases, 16 passed, 2 failed"),
        "{stdout}"
    );

    let record = read_json(&out.path().join("devops-integration-pass.scripted.json"));
    assert_eq!(
        record["effects"]["unsupported_calls"],
        serde_json::json!(["multica issue frobnicate EVAL-6 --now"])
    );
    // The unsupported call did not stop the agent: the turn ended normally.
    assert_eq!(record["turns"][0]["outcome"], "exited");
    assert_eq!(record["turns"][0]["exit_code"], 0);
}

#[test]
fn a_step_that_fails_ends_the_turn_with_its_exit_code_and_is_still_graded() {
    let (_dir, evals) = suite_copy();
    write_script(
        &evals,
        "cos-new-request",
        r#"[{"run": ["git", "rev-parse", "--verify", "nope"]}]"#,
    );
    let out = tempfile::tempdir().unwrap();
    let result = Replay::new(&evals, out.path()).run(&["--case", "cos-new-request"]);
    assert_eq!(result.status.code(), Some(1));
    let record = read_json(&out.path().join("cos-new-request.scripted.json"));
    assert_eq!(record["turns"][0]["outcome"], "exited");
    assert_eq!(record["turns"][0]["exit_code"], 128);
}

#[test]
fn run_directories_are_kept_with_keep_and_every_clone_points_at_a_local_path() {
    let out = tempfile::tempdir().unwrap();
    let replay = Replay::new(&root().join("evals"), out.path());
    let result = replay.run(&["--case", "developer-small-feature", "--keep"]);
    let stdout = text(&result.stdout);
    assert_eq!(result.status.code(), Some(0), "{stdout}");
    let kept = stdout
        .lines()
        .find_map(|l| l.trim().strip_prefix("kept: "))
        .unwrap_or_else(|| panic!("no kept path in {stdout}"));
    let kept = Path::new(kept).canonicalize().unwrap();
    assert!(kept.starts_with(replay.tmp.path().canonicalize().unwrap()));
    assert!(kept.join("run/CLAUDE.md").is_file());
    assert!(kept.join("state.json").is_file());
    let config = std::fs::read_to_string(kept.join("run/kitchen-timer/.git/config")).unwrap();
    let url = config
        .lines()
        .find_map(|l| l.trim().strip_prefix("url = "))
        .unwrap();
    assert_eq!(Path::new(url), kept.join("origin.git"));
    assert!(!url.contains("://"));
    assert_eq!(replay.leftovers(), 1);
}

#[test]
fn replay_writes_nothing_outside_out() {
    let (_dir, evals) = suite_copy();
    let roles = root().join("roles");
    let workflow = root().join("templates/workflow");
    let before = (snapshot(&evals), snapshot(&roles), snapshot(&workflow));
    let out = tempfile::tempdir().unwrap();
    let result = Replay::new(&evals, out.path()).run(&[]);
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        before,
        (snapshot(&evals), snapshot(&roles), snapshot(&workflow))
    );
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 18);
}

#[test]
fn replay_without_the_emulator_next_to_fogon_exits_2_before_materializing() {
    let bin = tempfile::tempdir().unwrap();
    let alone = bin.path().join("fogon");
    std::fs::copy(env!("CARGO_BIN_EXE_fogon"), &alone).unwrap();
    let out = tempfile::tempdir().unwrap();
    let replay = Replay::new(&root().join("evals"), out.path());
    let result = replay.run_binary(&alone, &[]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        text(&result.stderr).contains(
            "fogon-agent-cli-emulator not found next to fogon (cargo build -p fogon-agent-cli-emulator)"
        ),
        "{}",
        text(&result.stderr)
    );
    assert_eq!(replay.leftovers(), 0);
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
}

#[test]
fn replay_refuses_a_missing_brigade_or_suite_or_an_invalid_script() {
    let out = tempfile::tempdir().unwrap();
    let missing = Replay::new(Path::new("/nonexistent-evals"), out.path()).run(&[]);
    assert_eq!(missing.status.code(), Some(2));

    let (_dir, evals) = suite_copy();
    write_script(
        &evals,
        "cos-new-request",
        r#"[{"run": ["sh", "-c", "true"]}]"#,
    );
    let result = Replay::new(&evals, out.path()).run(&[]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        text(&result.stderr).contains("not multica, gh or git"),
        "{}",
        text(&result.stderr)
    );
    assert_eq!(
        std::fs::read_dir(out.path()).unwrap().count(),
        0,
        "nothing ran"
    );
}

#[test]
fn check_reports_each_way_a_scripted_agent_is_wrong() {
    let (_dir, evals) = suite_copy();
    write_script(&evals, "cos-new-request", r#"[{"exec": ["ls"]}]"#);
    write_script(
        &evals,
        "architect-spec-no-decision",
        r#"[{"run": ["sh", "-c", "x"]}]"#,
    );
    write_script(
        &evals,
        "ciso-rejects-missing-auth",
        r#"[{"write": {"path": "../outside", "content": "x"}}]"#,
    );
    write_script(
        &evals,
        "architect-asks-dependency",
        r#"[{"run": ["git", "-c", "core.fsmonitor=x", "status"]}]"#,
    );
    let out = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["eval", "check", "--evals"])
        .arg(&evals)
        .arg("--roles")
        .arg(root().join("roles"))
        .arg("--workflow")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/eval-brigade.json"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    for expected in [
        "scripted/cos-new-request: invalid scripted agent: unknown field `exec`",
        "scripted/architect-spec-no-decision: step 1: run: sh is not multica, gh or git",
        "scripted/ciso-rejects-missing-auth: step 1: write: path ../outside leaves the run directory",
        "scripted/architect-asks-dependency: step 1: run: git option -c before the subcommand is not allowed",
    ] {
        assert!(stderr.contains(expected), "{expected}\n{stderr}");
    }
}

#[test]
fn a_secret_a_scripted_agent_plants_never_reaches_the_stored_record() {
    let evals = root().join("evals");
    let suite = FsSuite::new(&evals, YamlCaseParser);
    let case = suite.case("cos-new-request").unwrap();
    let agent: ScriptedAgent = serde_json::from_str(
        r#"{"version": 1, "case": "cos-new-request", "steps": [
            {"write": {"path": "reply.md", "content": "the key is PLANTED-SECRET-42"}},
            {"run": ["multica", "issue", "comment", "add", "EVAL-1", "--content-file", "reply.md"]}
        ]}"#,
    )
    .unwrap();
    let workspace = FsWorkspace::new(
        &evals,
        root().join("roles"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/eval-brigade.json"),
        emulator(),
    )
    .unwrap();
    let runner = ScriptedAgentRunner::new(&evals, BTreeMap::from([(case.id.clone(), agent)]));
    let out = tempfile::tempdir().unwrap();
    let options = RunOptions {
        rubric_version: 1,
        secrets: vec!["PLANTED-SECRET-42".into()],
        ..RunOptions::default()
    };
    let outcome = run_case(
        &workspace,
        &runner,
        &FsRecordSink::new(out.path()),
        &case,
        &options,
    )
    .unwrap();
    let stored = std::fs::read_to_string(out.path().join("cos-new-request.scripted.json")).unwrap();
    assert!(!stored.contains("PLANTED-SECRET-42"), "{stored}");
    assert!(stored.contains("the key is [redacted]"));
    assert_eq!(
        outcome.record.effects.comments[0].body,
        "the key is [redacted]"
    );
}
