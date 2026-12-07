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
    let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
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
    std::fs::write(clone.join("mine.txt"), "the role's work\n").unwrap();
    let out = prepare(&s, &["--repo", URL], &event(&s.run));
    assert_eq!(out.code, Some(0));
    assert!(!clone.join(".git").exists());
    assert!(!clone.join("README.md").exists());
    assert_eq!(
        std::fs::read_to_string(clone.join("mine.txt")).unwrap(),
        "the role's work\n"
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
fn bad_input_never_fails_the_turn_and_clones_nothing() {
    let s = scene();
    let relative = json!({"cwd": "run"}).to_string();
    let missing = json!({"cwd": s.root.join("nowhere")}).to_string();
    for stdin in [
        b"not json".to_vec(),
        b"{}".to_vec(),
        relative.into_bytes(),
        missing.into_bytes(),
    ] {
        let out = prepare(&s, &["--repo", URL], &stdin);
        assert_eq!(out.code, Some(0));
        assert!(out.stderr.contains("nothing cloned"), "{}", out.stderr);
    }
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
