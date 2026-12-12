//! `fogon sandbox up/down/status` (D149): the runtime makes the sandboxes on demand; the commands
//! only look at them and stop or remove them. A fake `sbx` records every call.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const FAKE_SBX: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_CALLS"
case " $* " in *" secret "*) cat > "$FAKE_DIR/secret-stdin"; exit 0 ;; esac
case "$1" in
  inspect) [ -f "$FAKE_DIR/exists-$2" ] || exit 1 ;;
  ls) if [ "$2" = --json ] && [ -f "$FAKE_DIR/ls.json" ]; then cat "$FAKE_DIR/ls.json"; elif [ "$2" = -q ]; then printf 'fogon-web\nfogon-api\nother\n'; else printf 'NAME AGENT STATUS\nfogon-web claude running\nfogon-default-claude-web-0123456789ab claude running\nother claude running\n'; fi ;;
esac
exit 0
"#;

struct Scene {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    calls: PathBuf,
    sbx: PathBuf,
}

fn scene(projects: &[&str]) -> Scene {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let sbx = home.join("sbx");
    fs::write(&sbx, FAKE_SBX).unwrap();
    fs::set_permissions(&sbx, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir_all(home.join(".fogon")).unwrap();
    let mut yaml = String::from(
        "orchestrator:\n  mode: local\nproviders: [claude-code]\nmemory:\n  repo: https://github.com/acme/memory\nagent_profiles:\n  - name: default\n    provider: claude-code\nprojects:\n",
    );
    for name in projects {
        let _ = write!(
            yaml,
            "  - name: {name}\n    agent_profile: default\n    repos:\n      - url: https://github.com/acme/{name}\n        home: true\n"
        );
    }
    fs::write(home.join(".fogon/factory.yaml"), yaml).unwrap();
    let calls = home.join("calls");
    Scene {
        _tmp: tmp,
        home,
        calls,
        sbx,
    }
}

fn run(scene: &Scene, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["sandbox"])
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &scene.home)
        .env("FOGON_SBX", &scene.sbx)
        .env("FAKE_CALLS", &scene.calls)
        .env("FAKE_DIR", &scene.home)
        .output()
        .unwrap()
}

fn calls(scene: &Scene) -> Vec<String> {
    fs::read_to_string(&scene.calls)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn work(scene: &Scene) -> String {
    format!("{}/.local/share/fogon/work", scene.home.display())
}

/// Two pair sandboxes (one per project) and an old per-project one.
fn listing(scene: &Scene) -> String {
    let work = work(scene);
    format!(
        r#"[{{"name":"fogon-default-claude-web-0123456789ab","workspaces":["{work}/web"]}},
        {{"name":"fogon-default-codex-api-fedcba987654","workspaces":["{work}/api"]}},
        {{"name":"fogon-web","workspaces":["{work}/web"]}},
        {{"name":"other","workspaces":["/elsewhere"]}}]"#
    )
}

#[test]
fn up_only_says_the_runtime_makes_the_sandboxes_on_demand() {
    let scene = scene(&["web", "api"]);
    let output = run(&scene, &["up"]);
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("on demand"), "{stdout}");
    assert!(stdout.contains("D149"), "{stdout}");
    assert_eq!(calls(&scene), Vec::<String>::new(), "up calls no sbx");
    // Scripts that pass project names keep working.
    assert_eq!(run(&scene, &["up", "web"]).status.code(), Some(0));
}

#[test]
fn status_lists_every_prefixed_sandbox_and_marks_the_old_ones() {
    let scene = scene(&["web"]);
    let output = run(&scene, &["status"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("fogon-default-claude-web-0123456789ab claude running"),
        "{stdout}"
    );
    assert!(!stdout.contains("other claude"), "{stdout}");
    let old = stdout
        .lines()
        .find(|line| line.contains("fogon-web claude running"))
        .unwrap();
    assert!(old.contains("unused since D149"), "{old}");
    let pair = stdout
        .lines()
        .find(|line| line.contains("0123456789ab"))
        .unwrap();
    assert!(!pair.contains("unused"), "{pair}");
}

#[test]
fn down_without_names_stops_every_prefixed_sandbox_and_remove_deletes_them() {
    let scene = scene(&["web"]);
    fs::write(scene.home.join("ls.json"), listing(&scene)).unwrap();
    let stopped = run(&scene, &["down"]);
    assert_eq!(stopped.status.code(), Some(0));
    let calls_now = calls(&scene);
    for name in [
        "fogon-default-claude-web-0123456789ab",
        "fogon-default-codex-api-fedcba987654",
        "fogon-web",
    ] {
        assert!(calls_now.contains(&format!("stop {name}")), "{calls_now:?}");
    }
    assert!(
        calls_now.iter().all(|c| !c.contains("other")),
        "{calls_now:?}"
    );
    run(&scene, &["down", "--remove", "fogon-web"]);
    assert!(calls(&scene).contains(&"rm -f fogon-web".to_owned()));
}

#[test]
fn down_project_touches_only_the_sandboxes_that_mount_that_projects_folder() {
    let scene = scene(&["web", "api"]);
    fs::write(scene.home.join("ls.json"), listing(&scene)).unwrap();
    let output = run(&scene, &["down", "--project", "web"]);
    assert_eq!(output.status.code(), Some(0));
    let calls_now = calls(&scene);
    let stops: Vec<&String> = calls_now
        .iter()
        .filter(|c| c.starts_with("stop "))
        .collect();
    assert_eq!(
        stops,
        [
            "stop fogon-default-claude-web-0123456789ab",
            "stop fogon-web"
        ],
        "{calls_now:?}"
    );
}

#[test]
fn down_with_a_name_that_is_not_a_sandbox_fails_before_stopping_anything() {
    let scene = scene(&["web"]);
    fs::write(scene.home.join("ls.json"), listing(&scene)).unwrap();
    let output = run(&scene, &["down", "nope"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        calls(&scene)
            .iter()
            .all(|c| !c.starts_with("stop ") && !c.starts_with("rm "))
    );
    // A project name finds its old per-project sandbox.
    assert_eq!(
        run(&scene, &["down", "--remove", "web"]).status.code(),
        Some(0)
    );
    assert!(calls(&scene).contains(&"rm -f fogon-web".to_owned()));
}

#[test]
fn the_commands_of_the_old_daemon_glue_are_gone() {
    let scene = scene(&["web"]);
    for command in ["serve", "bridge", "service", "exec", "relay"] {
        let output = run(&scene, &[command]);
        assert_eq!(output.status.code(), Some(2), "{command}");
    }
}
