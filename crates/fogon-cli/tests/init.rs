//! `fogon init`: the machine-level setup without a terminal (every question has a flag). Local by
//! default, remote with a URL and a login; `factory.yaml` never holds a token.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use support::{Machine, Server, text};

fn file(machine: &Machine) -> PathBuf {
    machine.home.path().join(".fogon/factory.yaml")
}

const QUIET: [&str; 4] = ["--no-input", "--yes", "--telemetry", "no"];

fn init(machine: &Machine, extra: &[&str], stdin: &str) -> std::process::Output {
    let mut args = vec!["init"];
    args.extend_from_slice(&QUIET);
    args.extend_from_slice(extra);
    machine.run(&args, stdin)
}

/// A git clone whose `origin` is `url`, with `.fogon/`, inside the machine's home (a folder must
/// be inside it to be opened).
fn clone_of(machine: &Machine, url: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(machine.home.path()).unwrap();
    for args in [vec!["init", "-q"], vec!["remote", "add", "origin", url]] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    fs::create_dir(dir.path().join(".fogon")).unwrap();
    dir
}

fn as_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn the_default_is_a_local_orchestrator_that_needs_no_login() {
    let machine = Machine::new();
    let run = init(&machine, &["--launcher", "host", "--skip-doctor"], "");
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let shown = text(&run.stdout);
    assert!(
        shown.contains("local orchestrator, launcher host"),
        "{shown}"
    );
    assert!(shown.contains("no login is needed"), "{shown}");
    assert!(shown.ends_with("Next: fogon sync\n"), "{shown}");
    let written = fs::read_to_string(file(&machine)).unwrap();
    assert!(
        written.contains("mode: \"local\"") || written.contains("mode: local"),
        "{written}"
    );
    assert!(written.contains("host"), "{written}");
    assert!(!written.contains("token:"), "{written}");
    assert_eq!(machine.keychain_entries(), Vec::<String>::new());
}

#[test]
fn a_remote_orchestrator_asks_for_its_token_and_keeps_it_out_of_the_file() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let run = init(
        &machine,
        &["--url", &server.url, "--token-stdin", "--skip-doctor"],
        &format!("{}\n", server.admin),
    );
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let shown = text(&run.stdout);
    assert!(shown.contains("accepted the token"), "{shown}");
    assert!(!shown.contains(&server.admin));
    let written = fs::read_to_string(file(&machine)).unwrap();
    assert!(written.contains("remote"), "{written}");
    assert!(written.contains(&server.url), "{written}");
    assert!(!written.contains(&server.admin), "{written}");
    assert_eq!(
        machine.keychain_entries(),
        std::slice::from_ref(&server.admin)
    );
}

#[test]
fn a_stored_token_that_works_is_reused() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    machine.run(
        &["login", "--url", &server.url, "--token-stdin"],
        &format!("{}\n", server.admin),
    );
    let run = init(&machine, &["--url", &server.url, "--skip-doctor"], "");
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    assert!(text(&run.stdout).contains("token already stored"));
}

#[test]
fn the_doctor_runs_at_the_end_and_its_failure_is_the_exit_code() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let run = init(
        &machine,
        &["--url", &server.url, "--token-stdin"],
        &format!("{}\n", server.admin),
    );
    // The orchestrator answers, but no runtime is registered yet.
    assert_eq!(run.status.code(), Some(1));
    let shown = text(&run.stdout);
    assert!(shown.contains("ok   orchestrator: version"), "{shown}");
    assert!(shown.contains("FAIL runtime for claude-code"), "{shown}");
}

#[test]
fn projects_with_sandboxes_wait_for_sandbox_up_before_the_doctor() {
    let machine = Machine::new();
    let clone = clone_of(&machine, "https://github.com/acme/web");
    let run = init(
        &machine,
        &[
            "--project",
            as_str(clone.path()),
            "--memory-repo",
            "https://github.com/acme/memory",
        ],
        "",
    );
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let shown = text(&run.stdout);
    assert!(
        shown.contains("skipped: the sandboxes do not exist yet"),
        "{shown}"
    );
    assert!(
        shown.contains("Next: fogon sandbox build, fogon sandbox up, fogon sync"),
        "{shown}"
    );
    let written = fs::read_to_string(file(&machine)).unwrap();
    assert!(written.contains("sbx"), "{written}");
}

#[test]
fn init_writes_no_projects_or_agent_profiles_and_opens_the_clone_as_a_folder() {
    let machine = Machine::new();
    let clone = clone_of(&machine, "https://github.com/acme/web");
    let run = init(
        &machine,
        &["--project", as_str(clone.path()), "--skip-doctor"],
        "",
    );
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let written = fs::read_to_string(file(&machine)).unwrap();
    assert!(!written.contains("projects:"), "{written}");
    assert!(!written.contains("agent_profiles:"), "{written}");
    assert!(!written.contains("home: true"), "{written}");
    let folders = fs::read_to_string(machine.home.path().join(".fogon/folders.yaml")).unwrap();
    assert!(folders.contains("web"), "{folders}");
    let project = fs::read_to_string(clone.path().join(".fogon/project.yaml")).unwrap();
    assert!(project.contains("https://github.com/acme/web"), "{project}");
}

#[test]
fn a_clone_outside_the_home_is_refused_before_anything_is_written() {
    let machine = Machine::new();
    let outside = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["remote", "add", "origin", "https://github.com/acme/web"],
    ] {
        std::process::Command::new("git")
            .arg("-C")
            .arg(outside.path())
            .args(args)
            .status()
            .unwrap();
    }
    fs::create_dir(outside.path().join(".fogon")).unwrap();
    let run = init(
        &machine,
        &["--project", as_str(outside.path()), "--skip-doctor"],
        "",
    );
    assert_eq!(run.status.code(), Some(2), "{}", text(&run.stderr));
    assert!(!file(&machine).exists());
}

#[test]
fn without_yes_nothing_is_written() {
    let machine = Machine::new();
    let run = machine.run(
        &["init", "--no-input", "--telemetry", "no", "--skip-doctor"],
        "",
    );
    assert_eq!(run.status.code(), Some(0));
    assert!(text(&run.stdout).contains("nothing written: pass --yes to write"));
    assert!(!file(&machine).exists());
}

#[test]
fn an_existing_file_is_kept_unless_replace_and_then_it_is_backed_up() {
    let machine = Machine::new();
    fs::create_dir_all(file(&machine).parent().unwrap()).unwrap();
    fs::write(file(&machine), "# mine\n").unwrap();
    let kept = init(&machine, &["--skip-doctor"], "");
    assert_eq!(kept.status.code(), Some(0), "{}", text(&kept.stderr));
    assert!(
        text(&kept.stdout).contains("keep "),
        "{}",
        text(&kept.stdout)
    );
    assert_eq!(fs::read_to_string(file(&machine)).unwrap(), "# mine\n");
    let replaced = init(&machine, &["--replace", "--skip-doctor"], "");
    assert_eq!(
        replaced.status.code(),
        Some(0),
        "{}",
        text(&replaced.stderr)
    );
    let backups: Vec<_> = fs::read_dir(file(&machine).parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("factory.yaml.bak.")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(backups[0].path()).unwrap(), "# mine\n");
}

#[test]
fn usage_errors_are_exit_code_two() {
    let machine = Machine::new();
    for (extra, said) in [
        (vec!["--mode", "remote"], "--url is required"),
        (
            vec!["--mode", "local", "--url", "http://127.0.0.1:1"],
            "--url needs --mode remote",
        ),
        (
            vec!["--url", "http://orchestrator.example.com"],
            "the URL is invalid",
        ),
    ] {
        let run = init(&machine, &extra, "");
        assert_eq!(run.status.code(), Some(2), "{extra:?}");
        assert!(
            text(&run.stderr).contains(said),
            "{extra:?}: {}",
            text(&run.stderr)
        );
    }
    let run = machine.run(&["init", "--no-input", "--yes"], "");
    assert_eq!(run.status.code(), Some(2));
    assert!(
        text(&run.stderr).contains("--telemetry"),
        "{}",
        text(&run.stderr)
    );
    assert!(!file(&machine).exists());
}

/// A directory on `PATH` with an executable `codex` that does nothing.
fn bin_with_codex() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let codex = dir.path().join("codex");
    fs::write(&codex, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[test]
fn codex_is_not_offered_until_fogon_can_run_it() {
    let machine = Machine::new();
    let bin = bin_with_codex();
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run = machine
        .command()
        .env("PATH", path)
        .args(["init"])
        .args(QUIET)
        .args(["--launcher", "host", "--skip-doctor"])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let shown = text(&run.stdout);
    assert!(!shown.contains("codex"), "{shown}");
    assert!(shown.contains("claude:"), "{shown}");
    let written = fs::read_to_string(file(&machine)).unwrap();
    assert!(!written.contains("codex"), "{written}");

    let run = init(&machine, &["--provider", "codex", "--replace"], "");
    assert_eq!(run.status.code(), Some(2), "{}", text(&run.stderr));
    assert!(text(&run.stderr).contains("codex"), "{}", text(&run.stderr));
}
