//! `fogon qa run` as a user runs it: every refusal of the validation half (part A1 of FOGO-74).
//!
//! The runner is started from a temporary "run directory" holding a `head` checkout (not a real
//! git repository: nothing here builds), so nothing outside it can be reached.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
/// What a valid request that is not at a real commit says: it got past validation.
const VALID: &str = "qa: --repo:";
const GOOD: &str = "version: 1\nname: good\nemulators:\n  multica: { seed: seed.json }\nsteps:\n  - { name: s, run: [fogon, doctor] }\n";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Run {
    dir: tempfile::TempDir,
}

impl Run {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
        std::fs::create_dir_all(dir.path().join("head/.fogon/tmp")).unwrap_or_default();
        std::fs::write(dir.path().join("head/seed.json"), "{}").unwrap_or_default();
        Self { dir }
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap_or(self.dir.path())).unwrap_or_default();
        std::fs::write(full, text).unwrap_or_default();
    }

    fn fogon(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fogon"))
            .current_dir(self.dir.path())
            .env_clear()
            .args(["qa", "run"])
            .args(args)
            .args(["--project", "fogon", "--branch", "fogon/FOGO-1"])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"))
    }

    /// Runs one scenario of the `head` checkout; returns the exit code and stderr.
    fn run(&self, file: &str) -> (i32, String) {
        let path = format!("head/{file}");
        let out = self.fogon(&[
            &path,
            "--repo",
            "head",
            "--commit",
            SHA,
            "--out",
            "head/.fogon/tmp/out",
        ]);
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

fn refused(text: &str, needle: &str) {
    let run = Run::new();
    run.write("head/s.yaml", text);
    let (code, stderr) = run.run("s.yaml");
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains(needle), "wanted {needle:?} in {stderr:?}");
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    assert!(!run.dir.path().join("head/.fogon/tmp/out").exists());
}

fn with_step(extra: &str) -> String {
    format!("version: 1\nname: bad\nsteps:\n  - {{ name: s, run: [fogon, doctor{extra}] }}\n")
}

#[test]
fn a_valid_scenario_in_a_directory_that_is_not_a_git_checkout_is_refused() {
    let run = Run::new();
    run.write("head/s.yaml", GOOD);
    let (code, stderr) = run.run("s.yaml");
    assert_eq!(code, 2);
    assert!(stderr.contains("--repo:"), "{stderr}");
    assert!(!run.dir.path().join("head/.fogon/tmp/out").exists());
}

#[test]
fn environment_keys_outside_the_allowlist_are_refused() {
    for key in [
        "GIT_CONFIG_PARAMETERS",
        "GIT_SSH_COMMAND",
        "DYLD_INSERT_LIBRARIES",
        "LD_PRELOAD",
        "SHELL",
        "FOGON_STATE_PATH",
        "FOGON_TEST_CREDENTIAL_STORE",
        "MULTICA_URL",
        "PATH",
        "HOME",
    ] {
        let text = format!(
            "version: 1\nname: bad\nenv: {{ {key}: x }}\nsteps:\n  - {{ name: s, run: [fogon] }}\n"
        );
        refused(&text, &format!("scenario \"bad\": env.\"{key}\":"));
    }
    for key in ["FOGON_EMULATOR_URL", "NO_COLOR"] {
        let run = Run::new();
        run.write("head/s.yaml", &format!("version: 1\nname: ok\nenv: {{ {key}: x }}\nsteps:\n  - {{ name: s, run: [fogon] }}\n"));
        assert!(run.run("s.yaml").1.contains(VALID), "{key}");
    }
}

#[test]
fn destinations_values_and_unknowns_are_refused() {
    let to = "version: 1\nname: bad\nfiles:\n  - { to: ../../.fogon/stations/qa/policy.json, from: seed.json }\nsteps:\n  - { name: s, run: [fogon] }\n";
    refused(to, "files[0].to");
    for dest in ["/abs", "~/x"] {
        refused(
            &to.replace("../../.fogon/stations/qa/policy.json", dest),
            "files[0].to",
        );
    }
    refused(
        &with_step("").replace("fogon, doctor]", "fogon], cwd: ../x"),
        "steps[0].cwd",
    );
    for arg in [
        "/etc/passwd",
        "--config=/tmp/x",
        "~/x",
        "work/../../x",
        "-o/abs",
        "-C~/x",
        "file:///etc/passwd",
    ] {
        refused(&with_step(&format!(", \"{arg}\"")), "steps[0].run[2]");
    }
    refused(&with_step(", \"{nope}\""), "unknown placeholder");
    refused(
        &with_step("").replace("run:", "shell: true, run:"),
        "unknown field",
    );
    refused(
        "version: 1\nname: bad\nrepos: [{ at: r, origin: \"git://x/r\" }]\nsteps:\n  - { name: s, run: [fogon] }\n",
        "repos[0].origin",
    );
    refused(
        &with_step("").replace("run: [fogon, doctor]", "run: [\"/bin/sh\", doctor]"),
        "run[0]",
    );
    refused(
        &with_step("").replace("[fogon, doctor]", "[fogon, doctor], input: [\"../x\"]"),
        "input[0]",
    );
}

#[test]
fn accepted_values_pass() {
    let run = Run::new();
    run.write(
        "head/s.yaml",
        &with_step(
            ", \"{tmp}/work/factory.yaml\", \"http://127.0.0.1:1/\", \"git@github.com:o/r.git\"",
        ),
    );
    assert!(run.run("s.yaml").1.contains(VALID));
}

#[test]
fn terminal_input_interrupt_and_fixture_keys_pass_validation() {
    for extra in [
        "doctor], tty: true",
        "doctor], interrupt_after_ms: 5",
        "doctor], input: [{ wait_for: Token, line: x }, \"y\"]",
    ] {
        let run = Run::new();
        run.write("head/s.yaml", &with_step("").replace("doctor]", extra));
        let (code, stderr) = run.run("s.yaml");
        assert_eq!(code, 2, "{extra}");
        assert!(stderr.contains(VALID), "{extra}: {stderr}");
    }
}

#[test]
fn sources_cannot_leave_the_checkout() {
    let run = Run::new();
    run.write("outside.json", "{}");
    run.write("head/s.yaml", GOOD);
    symlink(
        run.dir.path().join("outside.json"),
        run.dir.path().join("head/link.json"),
    )
    .unwrap_or_default();
    run.write(
        "head/l.yaml",
        &GOOD
            .replace("seed.json", "link.json")
            .replace("good", "linked"),
    );
    let (code, stderr) = run.run("l.yaml");
    assert_eq!(code, 2);
    assert!(stderr.contains("symlink"), "{stderr}");
    run.write(
        "head/e.yaml",
        &GOOD
            .replace("seed.json", "../outside.json")
            .replace("good", "escape"),
    );
    assert!(run.run("e.yaml").1.contains("emulators.multica.seed"));
    run.write(
        "head/m.yaml",
        &GOOD
            .replace("seed.json", "missing.json")
            .replace("good", "missing"),
    );
    assert!(run.run("m.yaml").1.contains("does not exist"));
}

#[test]
fn checkouts_and_scenario_files_are_confined() {
    let run = Run::new();
    run.write("head/s.yaml", GOOD);
    run.write("outside.yaml", GOOD);
    std::fs::create_dir_all(run.dir.path().join("head/nested")).unwrap_or_default();
    symlink(
        run.dir.path().join("head/s.yaml"),
        run.dir.path().join("head/link.yaml"),
    )
    .unwrap_or_default();
    let base = run.dir.path().join("head/nested");
    let base = base.to_string_lossy();
    let cases: [(&[&str], &str); 5] = [
        (&["head/link.yaml", "--repo", "head"], "regular file"),
        (&["outside.yaml", "--repo", "head"], "outside the checkouts"),
        (
            &["head/s.yaml", "--repo", ".."],
            "--repo must be a directory inside",
        ),
        (
            &[
                "head/s.yaml",
                "--repo",
                "head",
                "--base",
                &base,
                "--base-commit",
                SHA,
            ],
            "must not contain one another",
        ),
        (
            &["head/s.yaml", "--repo", "head", "--commit", "nothex!"],
            "commit",
        ),
    ];
    for (args, needle) in cases {
        let mut all = args.to_vec();
        if !all.contains(&"--commit") {
            all.extend(["--commit", SHA]);
        }
        all.extend(["--out", "head/.fogon/tmp/out"]);
        let out = run.fogon(&all);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains(needle), "{args:?}: {stderr}");
    }
}

#[test]
fn every_committed_scenario_is_valid() {
    // The directory test (AC 24): validated without running it. A scenario that is valid is
    // refused only by the git preconditions (these runs use a made-up commit).
    let root = root()
        .canonicalize()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let parent = root.parent().unwrap_or(&root);
    let name = root
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut files: Vec<String> = std::fs::read_dir(root.join("qa/scenarios"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .map(|p| {
            format!(
                "{name}/qa/scenarios/{}",
                p.file_name().unwrap_or_default().to_string_lossy()
            )
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "qa/scenarios holds the example");
    let out_dir = format!("{name}/.fogon/tmp/qa-test");
    let mut args: Vec<&str> = files.iter().map(String::as_str).collect();
    args.extend(["--repo", &name, "--commit", SHA, "--out", &out_dir]);
    args.extend(["--project", "fogon", "--branch", "fogon/FOGO-1"]);
    let out = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .current_dir(parent)
        .env_clear()
        .args(["qa", "run"])
        .args(&args)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr.contains(VALID), "{stderr}");
}
