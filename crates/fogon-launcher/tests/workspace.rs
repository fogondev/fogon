//! The workspace of a ticket: the clone logic of the old `prepare-run` hook, as a step of the
//! runtime. The rules moved with the code: clone what is missing, never touch what exists, never
//! follow a link, refuse a bad URL, stage privately.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_core::work::domain::TicketKey;
use fogon_core::work::runtime::Workspace;
use fogon_launcher::GitWorkspace;

const URL: &str = "https://github.com/example/kitchen";

struct Scene {
    _temp: tempfile::TempDir,
    root: PathBuf,
    git_env: Vec<(String, String)>,
}

fn git(dir: &Path, gitconfig: &Path, args: &[&str]) {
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
}

/// A bare origin with one commit; `https://github.com/example/<name>` is served from disk.
fn scene() -> Scene {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let gitconfig = base.join("gitconfig");
    let remotes = base.join("remotes");
    std::fs::create_dir(&remotes).unwrap();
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
    git(&base, &gitconfig, &["init", "-q", "seed"]);
    std::fs::write(base.join("seed/README.md"), "kitchen\n").unwrap();
    git(&base.join("seed"), &gitconfig, &["add", "."]);
    git(&base.join("seed"), &gitconfig, &["commit", "-qm", "init"]);
    git(
        &base.join("seed"),
        &gitconfig,
        &[
            "push",
            "-q",
            remotes.join("kitchen").to_str().unwrap(),
            "HEAD:refs/heads/main",
        ],
    );
    let root = base.join("runtime");
    Scene {
        git_env: vec![
            (
                "GIT_CONFIG_GLOBAL".to_owned(),
                gitconfig.display().to_string(),
            ),
            ("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()),
        ],
        root,
        _temp: temp,
    }
}

fn workspace(scene: &Scene, urls: &[&str]) -> GitWorkspace {
    GitWorkspace::new(
        scene.root.clone(),
        BTreeMap::from([(
            "fogon".to_owned(),
            urls.iter().map(|&u| u.to_owned()).collect(),
        )]),
    )
    .with_git_env(scene.git_env.clone())
}

fn key() -> TicketKey {
    "FOGO-4".parse().unwrap()
}

#[tokio::test]
async fn the_directory_is_work_project_key_and_gets_the_missing_clone() {
    let scene = scene();
    let dir = workspace(&scene, &[URL])
        .prepare("fogon", &key())
        .await
        .unwrap();
    assert_eq!(
        dir,
        scene
            .root
            .canonicalize()
            .unwrap_or(scene.root.clone())
            .join("work/fogon/FOGO-4")
    );
    assert!(dir.join("kitchen/README.md").is_file());
    assert!(dir.join("kitchen/.git").is_dir());
}

#[tokio::test]
async fn a_second_turn_keeps_what_the_first_left_there() {
    let scene = scene();
    let workspace = workspace(&scene, &[URL]);
    let dir = workspace.prepare("fogon", &key()).await.unwrap();
    std::fs::write(dir.join("kitchen/wip.txt"), "work in progress").unwrap();
    let again = workspace.prepare("fogon", &key()).await.unwrap();
    assert_eq!(again, dir);
    assert!(
        dir.join("kitchen/wip.txt").is_file(),
        "no second clone over it"
    );
}

#[tokio::test]
async fn a_link_where_the_clone_goes_is_left_alone() {
    let scene = scene();
    let dir = workspace(&scene, &[])
        .prepare("fogon", &key())
        .await
        .unwrap();
    std::os::unix::fs::symlink("/nonexistent", dir.join("kitchen")).unwrap();
    workspace(&scene, &[URL])
        .prepare("fogon", &key())
        .await
        .unwrap();
    assert!(
        std::fs::symlink_metadata(dir.join("kitchen"))
            .unwrap()
            .is_symlink()
    );
}

#[tokio::test]
async fn a_url_that_is_not_accepted_fails_the_workspace_and_clones_nothing() {
    let scene = scene();
    let error = workspace(&scene, &["file:///etc"])
        .prepare("fogon", &key())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("not cloned"), "{error}");
    let dir = scene.root.join("work/fogon/FOGO-4");
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
}

#[tokio::test]
async fn a_project_name_that_is_not_plain_is_refused() {
    let scene = scene();
    let error = GitWorkspace::new(scene.root.clone(), BTreeMap::new())
        .prepare("../escape", &key())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("plain project name"));
}

#[tokio::test]
async fn the_staging_area_is_private_and_holds_no_leftover_after_a_clone() {
    let scene = scene();
    let workspace = workspace(&scene, &[URL]);
    workspace.prepare("fogon", &key()).await.unwrap();
    let staging = workspace.staging();
    assert_eq!(
        std::fs::metadata(&staging).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(std::fs::read_dir(staging).unwrap().count(), 0);
}

/// Two agents on the same ticket of a project never share a directory (T2.2).
#[tokio::test]
async fn each_agent_of_a_ticket_gets_its_own_directory() {
    use fogon_core::work::domain::AgentName;
    let scene = scene();
    let workspace = workspace(&scene, &[URL]);
    let (builder, reviewer) = (
        AgentName::new("builder").unwrap(),
        AgentName::new("reviewer").unwrap(),
    );
    let first = workspace
        .prepare_for("fogon", Some(&builder), &key())
        .await
        .unwrap();
    let second = workspace
        .prepare_for("fogon", Some(&reviewer), &key())
        .await
        .unwrap();
    let root = scene.root.canonicalize().unwrap_or(scene.root.clone());
    assert_eq!(first, root.join("work/fogon/builder/FOGO-4"));
    assert_eq!(second, root.join("work/fogon/reviewer/FOGO-4"));
    assert!(first.join("kitchen/.git").is_dir());
    assert!(second.join("kitchen/.git").is_dir());
}

/// A ticket's directory from before agents (`work/<project>/<KEY>`) moves to the first agent that
/// prepares it, so work in progress is not left behind by the upgrade (T2.2).
#[tokio::test]
async fn the_directory_of_a_ticket_from_before_agents_moves_to_its_agent() {
    use fogon_core::work::domain::AgentName;
    let scene = scene();
    let workspace = workspace(&scene, &[URL]);
    let legacy = workspace.prepare("fogon", &key()).await.unwrap();
    std::fs::write(legacy.join("kitchen/wip.txt"), "unsaved").unwrap();
    let agent = AgentName::new("fogon-agent").unwrap();
    let dir = workspace
        .prepare_for("fogon", Some(&agent), &key())
        .await
        .unwrap();
    assert!(
        dir.ends_with("work/fogon/fogon-agent/FOGO-4"),
        "{}",
        dir.display()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("kitchen/wip.txt")).unwrap(),
        "unsaved"
    );
    assert!(!legacy.exists(), "the old directory is gone");
}
