//! The recipe of a run (D85, S6): `fogon sandbox exec` writes, on the host and before the turn
//! starts, `~/.fogon/run/recipes/<run id>.json`, and never fails a turn because of it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Copies the recipe as `sbx` finds it when the turn starts.
const FAKE_SBX: &str = r#"#!/bin/sh
case " $*" in
  *" -i "*) ;;
  *) exit 0 ;;
esac
echo "$*" > "$FAKE_DIR/args"
cp "$HOME/.fogon/run/recipes/t1.json" "$FAKE_DIR/recipe_at_start" 2>/dev/null
exit 0
"#;

struct Scene {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    fake: PathBuf,
    dir: PathBuf,
}

fn scene() -> Scene {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let fake = home.join("sbx");
    fs::write(&fake, FAKE_SBX).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let dir = home.join("fake");
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(home.join("multica_workspaces/w")).unwrap();
    fs::create_dir_all(home.join(".fogon")).unwrap();
    fs::write(
        home.join(".fogon/sandbox.env"),
        "CLAUDE_CODE_OAUTH_TOKEN=oauth_secret\n",
    )
    .unwrap();
    Scene {
        _tmp: tmp,
        home,
        fake,
        dir,
    }
}

fn run(scene: &Scene, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["sandbox", "exec", "-p"])
        .args(extra)
        .current_dir(scene.home.join("multica_workspaces/w"))
        .env_clear()
        .env("HOME", &scene.home)
        .env("PATH", "/usr/bin:/bin")
        .env("FOGON_SBX", &scene.fake)
        .env("FAKE_DIR", &scene.dir)
        .env("MULTICA_AGENT_NAME", "Developer")
        .env("MULTICA_TASK_ID", "t1")
        .env("MULTICA_TOKEN", "mat_secret")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap()
}

fn recipes(scene: &Scene) -> PathBuf {
    scene.home.join(".fogon/run/recipes")
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn sha256_of_file(path: &Path) -> String {
    for program in [["sha256sum"].as_slice(), ["shasum", "-a", "256"].as_slice()] {
        if let Ok(out) = Command::new(program[0])
            .args(&program[1..])
            .arg(path)
            .output()
            && out.status.success()
        {
            return String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .next()
                .unwrap()
                .to_owned();
        }
    }
    panic!("no sha256 tool");
}

#[test]
fn the_recipe_is_written_before_the_turn_with_every_field() {
    let scene = scene();
    let output = run(&scene, &["--model", "sonnet"]);
    assert!(output.status.success());
    let seen = json(&scene.dir.join("recipe_at_start"));
    let kept = json(&recipes(&scene).join("t1.json"));
    assert_eq!(seen, kept, "the file the turn found is the one kept");
    assert_eq!(kept["schema"], "fogon.recipe/v1");
    assert_eq!(kept["run_id"], "t1");
    assert_eq!(kept["role"], "developer");
    assert_eq!(kept["model"], "sonnet");
    assert_eq!(kept["toggles"], serde_json::json!({ "handoff_tool": true }));
    assert_eq!(kept["fogon_version"], env!("CARGO_PKG_VERSION"));
    let commit = kept["fogon_commit"].as_str().unwrap();
    assert!(
        commit == "unknown" || commit.chars().all(|c| c.is_ascii_hexdigit()),
        "{commit}"
    );
    let started = kept["started_at"].as_str().unwrap();
    assert!(
        started.len() == 20 && started.ends_with('Z') && started.as_bytes()[10] == b'T',
        "{started}"
    );
    let role_md = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roles/developer/ROLE.md");
    assert_eq!(kept["role_md_sha256"], sha256_of_file(&role_md));
}

#[test]
fn the_file_is_private_and_the_directory_closed() {
    let scene = scene();
    assert!(run(&scene, &[]).status.success());
    assert_eq!(mode(&recipes(&scene)), 0o700);
    assert_eq!(mode(&recipes(&scene).join("t1.json")), 0o600);
    let leftovers: Vec<_> = fs::read_dir(recipes(&scene)).unwrap().flatten().collect();
    assert_eq!(leftovers.len(), 1, "no temporary file stays: {leftovers:?}");
}

#[test]
fn no_environment_value_reaches_the_file() {
    let scene = scene();
    assert!(run(&scene, &[]).status.success());
    let text = fs::read_to_string(recipes(&scene).join("t1.json")).unwrap();
    for secret in ["mat_secret", "oauth_secret"] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[test]
fn the_policy_hash_is_the_one_recorded_when_the_sandbox_was_made() {
    let scene = scene();
    fs::create_dir_all(scene.home.join(".fogon/sandbox")).unwrap();
    fs::write(
        scene.home.join(".fogon/sandbox/policy-hashes.json"),
        r#"{"developer":"abc123","qa":"zzz"}"#,
    )
    .unwrap();
    assert!(run(&scene, &[]).status.success());
    assert_eq!(
        json(&recipes(&scene).join("t1.json"))["policy_sha256"],
        "abc123"
    );
}

#[test]
fn a_missing_policy_hash_is_null_and_the_turn_still_runs() {
    let scene = scene();
    let output = run(&scene, &[]);
    assert!(output.status.success());
    assert!(scene.dir.join("args").exists());
    let kept = json(&recipes(&scene).join("t1.json"));
    assert!(kept["policy_sha256"].is_null());
    assert!(kept["model"].is_null());
}

#[test]
fn a_planted_symlink_at_the_file_is_replaced_and_its_target_untouched() {
    let scene = scene();
    fs::create_dir_all(recipes(&scene)).unwrap();
    fs::set_permissions(recipes(&scene), fs::Permissions::from_mode(0o700)).unwrap();
    let target = scene.home.join("target");
    fs::write(&target, "keep").unwrap();
    symlink(&target, recipes(&scene).join("t1.json")).unwrap();
    assert!(run(&scene, &[]).status.success());
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    let path = recipes(&scene).join("t1.json");
    assert!(!fs::symlink_metadata(&path).unwrap().is_symlink());
    assert_eq!(json(&path)["run_id"], "t1");
}

#[test]
fn a_symlinked_recipes_directory_is_refused_but_the_turn_runs() {
    let scene = scene();
    let target = scene.home.join("elsewhere");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(scene.home.join(".fogon/run")).unwrap();
    symlink(&target, recipes(&scene)).unwrap();
    let output = run(&scene, &[]);
    assert!(output.status.success(), "a recipe never fails a turn");
    assert!(scene.dir.join("args").exists());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("recipe"), "{stderr}");
    assert!(!stderr.contains("mat_secret"), "{stderr}");
}
