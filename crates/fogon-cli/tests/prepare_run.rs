//! `fogon prepare-run` as Claude Code runs it before each turn (D70): the hook event on stdin,
//! a clone of every project repository the run directory lacks, and never a failed turn.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::json;

const URL: &str = "https://github.com/example/kitchen";

struct Scene {
    _temp: tempfile::TempDir,
    root: PathBuf,
    run: PathBuf,
    gitconfig: PathBuf,
}

struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn git(dir: &Path, gitconfig: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", gitconfig)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// A bare origin with one commit on `main`. The run's git config serves every
/// `https://github.com/example/<name>` from `remotes/<name>`, so nothing reaches the network.
fn scene() -> Scene {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let gitconfig = root.join("gitconfig");
    let remotes = root.join("remotes");
    std::fs::create_dir(&remotes).unwrap();
    let origin = remotes.join("kitchen");
    std::fs::write(
        &gitconfig,
        format!(
            "[user]\n\tname = t\n\temail = t@t.invalid\n[init]\n\tdefaultBranch = main\n\
             [url \"file://{}/\"]\n\tinsteadOf = https://github.com/example/\n",
            remotes.display()
        ),
    )
    .unwrap();
    git(&remotes, &gitconfig, &["init", "-q", "--bare", "kitchen"]);
    git(&root, &gitconfig, &["init", "-q", "work"]);
    std::fs::write(root.join("work/README.md"), "kitchen\n").unwrap();
    git(&root.join("work"), &gitconfig, &["add", "."]);
    git(&root.join("work"), &gitconfig, &["commit", "-qm", "init"]);
    git(
        &root.join("work"),
        &gitconfig,
        &[
            "push",
            "-q",
            origin.to_str().unwrap(),
            "HEAD:refs/heads/main",
        ],
    );
    let run = root.join("run");
    std::fs::create_dir(&run).unwrap();
    Scene {
        _temp: temp,
        root,
        run,
        gitconfig,
    }
}

fn prepare(scene: &Scene, args: &[&str], stdin: &[u8]) -> Out {
    prepare_in(scene, Some(&scene.run), args, stdin)
}

/// Runs the hook with `CLAUDE_PROJECT_DIR` set to `project` (unset for `None`).
fn prepare_in(scene: &Scene, project: Option<&Path>, args: &[&str], stdin: &[u8]) -> Out {
    prepare_with(scene, project, None, args, stdin)
}

/// Like `prepare_in`, with `FOGON_PREPARE_RUN_STAGING` set to `staging` (unset for `None`).
fn prepare_with(
    scene: &Scene,
    project: Option<&Path>,
    staging: Option<&Path>,
    args: &[&str],
    stdin: &[u8],
) -> Out {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command.env_remove("CLAUDE_PROJECT_DIR");
    command.env_remove("FOGON_PREPARE_RUN_STAGING");
    if let Some(staging) = staging {
        command.env("FOGON_PREPARE_RUN_STAGING", staging);
    }
    if let Some(project) = project {
        command.env("CLAUDE_PROJECT_DIR", project);
    }
    let mut child = command
        .arg("prepare-run")
        .args(args)
        .env("GIT_CONFIG_GLOBAL", &scene.gitconfig)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &scene.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let output = child.wait_with_output().unwrap();
    Out {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn event(cwd: &Path) -> Vec<u8> {
    json!({"hook_event_name": "UserPromptSubmit", "cwd": cwd, "prompt": "go"})
        .to_string()
        .into_bytes()
}

#[test]
fn a_missing_repository_is_cloned_into_the_run_directory_without_hooks() {
    let s = scene();
    let out = prepare(&s, &["--repo", URL], &event(&s.run));
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    let clone = s.run.join("kitchen");
    assert_eq!(
        std::fs::read_to_string(clone.join("README.md")).unwrap(),
        "kitchen\n"
    );
    // An empty template: no sample hooks, so nothing in .git/hooks for the sandbox to protect.
    let hooks = clone.join(".git/hooks");
    assert!(!hooks.exists() || std::fs::read_dir(&hooks).unwrap().next().is_none());
    assert_eq!(
        git(&clone, &s.gitconfig, &["config", "remote.origin.url"]).trim(),
        URL
    );
    assert!(out.stdout.contains("kitchen"), "{}", out.stdout);
}

#[test]
fn an_existing_path_is_never_touched() {
    let s = scene();
    let clone = s.run.join("kitchen");
    std::fs::create_dir(&clone).unwrap();
    std::fs::write(clone.join("mine.txt"), "the agent's work\n").unwrap();
    let out = prepare(&s, &["--repo", URL], &event(&s.run));
    assert_eq!(out.code, Some(0));
    assert!(!clone.join(".git").exists());
    assert!(!clone.join("README.md").exists());
    assert_eq!(
        std::fs::read_to_string(clone.join("mine.txt")).unwrap(),
        "the agent's work\n"
    );
    assert_eq!(out.stdout, "");
}

#[test]
fn a_second_turn_leaves_the_clone_as_the_role_left_it() {
    let s = scene();
    assert_eq!(prepare(&s, &["--repo", URL], &event(&s.run)).code, Some(0));
    let clone = s.run.join("kitchen");
    std::fs::write(clone.join("README.md"), "edited\n").unwrap();
    assert_eq!(prepare(&s, &["--repo", URL], &event(&s.run)).code, Some(0));
    assert_eq!(
        std::fs::read_to_string(clone.join("README.md")).unwrap(),
        "edited\n"
    );
}

#[test]
fn a_bad_project_directory_never_fails_the_turn_and_clones_nothing() {
    let s = scene();
    let elsewhere = s.root.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let link = s.root.join("link");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    let relative = PathBuf::from("run");
    let missing = s.root.join("nowhere");
    let through_link = link.join(".");
    for project in [
        None,
        Some(&relative),
        Some(&missing),
        Some(&link),
        Some(&through_link),
    ] {
        let out = prepare_in(
            &s,
            project.map(PathBuf::as_path),
            &["--repo", URL],
            &event(&s.run),
        );
        assert_eq!(out.code, Some(0));
        assert!(
            out.stderr.contains("nothing cloned"),
            "{project:?}: {}",
            out.stderr
        );
    }
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(!s.run.join("kitchen").exists());
}

/// CISO Q1: the agent moves the session's cwd with `cd`, so the event's cwd never decides where
/// the clone goes; the session's project directory does.
#[test]
fn the_event_cwd_never_moves_the_clone() {
    let s = scene();
    let elsewhere = s.root.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    for stdin in [event(&elsewhere), b"not json".to_vec()] {
        let out = prepare(&s, &["--repo", URL], &stdin);
        assert_eq!(out.code, Some(0), "{}", out.stderr);
    }
    assert!(s.run.join("kitchen/README.md").exists());
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
}

/// The clone is built outside the run directory and moved in whole: nothing half-made stays in
/// the private staging area either.
#[test]
fn the_staging_area_is_private_and_left_empty() {
    let s = scene();
    assert_eq!(prepare(&s, &["--repo", URL], &event(&s.run)).code, Some(0));
    let staging = s.root.join(".fogon/run/prepare-run");
    let mode = std::fs::metadata(&staging).unwrap().permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o700
    );
    assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
}

#[test]
fn the_staging_variable_moves_the_staging_area_next_to_the_run_directory() {
    // D82: inside a sandbox the run directory is a mount of the host; a clone built on the
    // VM's own disk cannot enter it with one `rename`, so the staging area moves onto the mount.
    let s = scene();
    let staging = s.root.join("workspaces-staging");
    let out = prepare_with(
        &s,
        Some(&s.run),
        Some(&staging),
        &["--repo", URL],
        &event(&s.run),
    );
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert!(s.run.join("kitchen/README.md").is_file(), "{}", out.stderr);
    let mode = std::fs::metadata(&staging).unwrap().permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o700
    );
    assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
    assert!(!s.root.join(".fogon/run/prepare-run").exists());
}

#[test]
fn a_relative_staging_variable_clones_nothing_and_never_fails_the_turn() {
    let s = scene();
    let out = prepare_with(
        &s,
        Some(&s.run),
        Some(Path::new("staging")),
        &["--repo", URL],
        &event(&s.run),
    );
    assert_eq!(out.code, Some(0));
    assert!(
        out.stderr
            .contains("FOGON_PREPARE_RUN_STAGING is not absolute; nothing cloned"),
        "{}",
        out.stderr
    );
    assert!(!s.run.join("kitchen").exists());
}

#[test]
fn only_https_repositories_with_a_plain_name_are_cloned() {
    let s = scene();
    for url in [
        "file:///etc",
        "http://github.com/example/kitchen",
        "https://github.com/example/..",
        "https://github.com/example/.hidden",
        "https://github.com/example/-x",
    ] {
        let out = prepare(&s, &["--repo", url], &event(&s.run));
        assert_eq!(out.code, Some(0));
        assert!(out.stderr.contains("not cloned"), "{url}: {}", out.stderr);
    }
    assert_eq!(std::fs::read_dir(&s.run).unwrap().count(), 0);
}

#[test]
fn a_failed_clone_leaves_nothing_behind() {
    let s = scene();
    let out = prepare(
        &s,
        &["--repo", "https://github.com/example/absent"],
        &event(&s.run),
    );
    assert_eq!(out.code, Some(0));
    assert!(out.stderr.contains("absent"), "{}", out.stderr);
    assert!(!s.run.join("absent").exists());
}

/// CISO Q3: a clone the hook's timeout killed leaves its staging copy; the next run removes
/// copies older than the timeout, and leaves a fresh one (another hook may be cloning).
#[test]
fn stale_staging_copies_are_removed_and_fresh_ones_kept() {
    let s = scene();
    let staging = s.root.join(".fogon/run/prepare-run");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::set_permissions(
        &staging,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let stale = staging.join("1-1");
    let fresh = staging.join("2-2");
    std::fs::create_dir_all(stale.join(".git")).unwrap();
    std::fs::create_dir(&fresh).unwrap();
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::open(&stale)
        .unwrap()
        .set_modified(hour_ago)
        .unwrap();
    assert_eq!(prepare(&s, &["--repo", URL], &event(&s.run)).code, Some(0));
    assert!(!stale.exists());
    assert!(fresh.exists());
}
