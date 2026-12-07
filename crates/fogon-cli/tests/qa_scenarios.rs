//! Every scenario the repository ships under `qa/scenarios/` runs end to end through `fogon qa run`
//! against binaries built from the committed tree (a scenario we ship must pass on the commit that
//! ships it). AC 24 only validates them; this runs them. It builds the workspace, so it is slow.

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(program: &str, args: &[&str], dir: &Path) -> String {
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap_or_else(|e| unreachable!("{program}: {e}"));
    assert!(out.status.success(), "{program} {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The committed tree as a clean one-commit checkout `head` in `run_dir`; returns its commit.
fn committed_tree(run_dir: &Path) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let head = run_dir.join("head");
    std::fs::create_dir_all(&head).unwrap_or_default();
    // The committed tree as a clean one-commit checkout: no history needed (CI clones are shallow).
    let archive = run_dir.join("tree.tar");
    run(
        "/usr/bin/git",
        &["archive", "-o", &archive.display().to_string(), "HEAD"],
        &root,
    );
    run(
        "/usr/bin/tar",
        &["-xf", &archive.display().to_string(), "-C", "head"],
        run_dir,
    );
    run("/usr/bin/git", &["init", "-q"], &head);
    run("/usr/bin/git", &["add", "-A"], &head);
    run(
        "/usr/bin/git",
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-q",
            "-m",
            "tree",
        ],
        &head,
    );
    run("/usr/bin/git", &["rev-parse", "HEAD"], &head)
}

#[test]
fn every_shipped_scenario_passes_on_the_committed_tree() {
    let run_dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let scratch = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let sha = committed_tree(run_dir.path());
    let head = run_dir.path().join("head");
    // The remote the runner clones from (the test seam): the committed tree as the branch under test.
    let remote = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let remote_url = remote.path().display().to_string();
    run("/usr/bin/git", &["init", "-q", "--bare"], remote.path());
    run(
        "/usr/bin/git",
        &["push", "-q", &remote_url, "HEAD:refs/heads/fogon/FOGO-1"],
        &head,
    );
    let mut files: Vec<String> = std::fs::read_dir(head.join("qa/scenarios"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .map(|p| {
            format!(
                "head/qa/scenarios/{}",
                p.file_name().unwrap_or_default().to_string_lossy()
            )
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "qa/scenarios holds at least the example");

    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .current_dir(run_dir.path())
        .env_clear()
        .env("TMPDIR", scratch.path())
        .env("FOGON_TEST_QA_SOURCE", &remote_url);
    for key in [
        "PATH",
        "HOME",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "RUSTUP_TOOLCHAIN",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    let out = command
        .args(["qa", "run"])
        .args(&files)
        .args([
            "--project",
            "fogon",
            "--branch",
            "fogon/FOGO-1",
            "--repo",
            "head",
            "--commit",
            &sha,
            "--out",
            "head/.fogon/tmp/out",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stdout}\n{stderr}");
    assert!(
        !stdout.contains("FAIL") && !stdout.contains("TIMEOUT"),
        "{stdout}"
    );
    assert!(stdout.lines().any(|l| l.starts_with("PASS ")), "{stdout}");
}
