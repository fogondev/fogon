//! `fogon sandbox exec` with a fake `sbx` (FOGO-192): the run's environment reaches `sbx` in a
//! private file, never on its command line, and the file is gone when the turn ends.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FAKE_SBX: &str = r#"#!/bin/sh
case " $*" in
  *" -i "*) ;;
  *) [ -f "$FAKE_DIR/pid" ] && kill "$(cat "$FAKE_DIR/pid")"; exit 0 ;;
esac
echo "$*" > "$FAKE_DIR/args"
while [ $# -gt 0 ]; do
  if [ "$1" = --env-file ]; then
    cp "$2" "$FAKE_DIR/envcopy"
    echo "$2" > "$FAKE_DIR/envpath"
    stat -c %a "$2" > "$FAKE_DIR/mode" 2>/dev/null || stat -f %Lp "$2" > "$FAKE_DIR/mode"
  fi
  shift
done
if [ "$FAKE_MODE" = wait ]; then
  echo $$ > "$FAKE_DIR/pid"
  trap 'exit 143' TERM
  touch "$FAKE_DIR/started"
  while :; do sleep 0.1; done
fi
exit "$FAKE_MODE"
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

fn command(scene: &Scene, fake: &Path, mode: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .args(["sandbox", "exec", "-p"])
        .current_dir(scene.home.join("multica_workspaces/w"))
        .env_clear()
        .env("HOME", &scene.home)
        .env("PATH", "/usr/bin:/bin")
        .env("FOGON_SBX", fake)
        .env("FAKE_DIR", &scene.dir)
        .env("FAKE_MODE", mode)
        .env("MULTICA_AGENT_NAME", "Developer")
        .env("MULTICA_TASK_ID", "t1")
        .env("MULTICA_TOKEN", "mat_secret")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn leftovers(scene: &Scene) -> Vec<PathBuf> {
    let dir = scene.home.join(".fogon/run/exec-env");
    fs::read_dir(dir).map_or_default(|entries| entries.flatten().map(|e| e.path()).collect())
}

fn read(scene: &Scene, name: &str) -> String {
    fs::read_to_string(scene.dir.join(name)).unwrap()
}

#[test]
fn the_env_file_carries_the_values_and_is_gone_after_success_and_failure() {
    for (mode, code) in [("0", 0), ("3", 3)] {
        let scene = scene();
        let status = command(&scene, &scene.fake, mode).status().unwrap();
        assert_eq!(status.code(), Some(code));
        let args = read(&scene, "args");
        assert!(!args.contains("mat_secret"), "{args}");
        assert!(!args.contains("oauth_secret"), "{args}");
        assert!(!args.contains(" -e "), "{args}");
        assert!(args.contains("--env-file"), "{args}");
        let copy = read(&scene, "envcopy");
        assert!(copy.contains("MULTICA_TOKEN=mat_secret\n"), "{copy}");
        assert!(
            copy.contains("CLAUDE_CODE_OAUTH_TOKEN=oauth_secret\n"),
            "{copy}"
        );
        assert_eq!(read(&scene, "mode").trim(), "600");
        let path = PathBuf::from(read(&scene, "envpath").trim());
        assert!(!path.exists());
        assert_eq!(leftovers(&scene).len(), 0);
    }
}

#[test]
fn a_cancel_removes_the_env_file() {
    let scene = scene();
    let mut child: Child = command(&scene, &scene.fake, "wait").spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !scene.dir.join("started").exists() {
        assert!(Instant::now() < deadline, "the fake sbx never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(leftovers(&scene).len(), 1);
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(143));
    assert_eq!(leftovers(&scene).len(), 0);
}

#[test]
fn a_spawn_failure_leaves_no_file_and_no_value() {
    let scene = scene();
    let missing = scene.home.join("no-such-sbx");
    let output = command(&scene, &missing, "0").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("mat_secret"), "{stderr}");
    assert_eq!(leftovers(&scene).len(), 0);
}

/// AC6: a directory that is a symlink is refused, and nothing is written through it.
#[test]
fn a_symlinked_env_directory_is_refused_and_its_target_stays_empty() {
    let scene = scene();
    let target = scene.home.join("elsewhere");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(scene.home.join(".fogon/run")).unwrap();
    std::os::unix::fs::symlink(&target, scene.home.join(".fogon/run/exec-env")).unwrap();
    let output = command(&scene, &scene.fake, "0").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("exec-env"), "{stderr}");
    assert!(!stderr.contains("mat_secret"), "{stderr}");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    assert!(!scene.dir.join("args").exists());
}

/// AC8: a run sweeps files an hour old, keeps fresh ones, and leaves other runs' files alone.
#[test]
fn a_run_sweeps_old_env_files_and_keeps_fresh_ones() {
    let scene = scene();
    let dir = scene.home.join(".fogon/run/exec-env");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let (old, fresh) = (dir.join("old-1.env"), dir.join("fresh-2.env"));
    fs::write(&old, "x").unwrap();
    fs::write(&fresh, "x").unwrap();
    let two_hours = std::time::SystemTime::now() - Duration::from_secs(7200);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(two_hours)
        .unwrap();
    let status = command(&scene, &scene.fake, "0").status().unwrap();
    assert_eq!(status.code(), Some(0));
    assert!(!old.exists());
    assert!(fresh.exists());
    assert_eq!(leftovers(&scene), vec![fresh]);
}
