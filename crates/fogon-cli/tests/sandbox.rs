//! `fogon sandbox up/down/status`: one sandbox per project, with the runtime gateway's network rule
//! for that sandbox only. A fake `sbx` records every call.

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
  ls) if [ "$2" = --json ] && [ -f "$FAKE_DIR/ls.json" ]; then cat "$FAKE_DIR/ls.json"; elif [ "$2" = -q ]; then printf 'fogon-web\nfogon-api\nother\n'; else printf 'NAME AGENT STATUS\nfogon-web claude running\n'; fi ;;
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

#[test]
fn up_makes_one_sandbox_per_project_named_with_the_prefix() {
    let scene = scene(&["web", "api"]);
    let output = run(&scene, &["up"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = calls(&scene);
    for (name, project, other) in [("fogon-web", "web", "api"), ("fogon-api", "api", "web")] {
        let create = calls
            .iter()
            .find(|call| call.starts_with("create --name ") && call.contains(name))
            .unwrap_or_else(|| panic!("{calls:?}"));
        // Only the project's own workspace folder is mounted: another project's checkouts, and
        // the work folder as a whole, stay out of its sandbox.
        let work = format!("{}/.local/share/fogon/work", scene.home.display());
        let words: Vec<&str> = create.split_whitespace().collect();
        assert!(
            words.contains(&format!("{work}/{project}").as_str()),
            "{create}"
        );
        assert!(
            !words.contains(&work.as_str()),
            "the whole root is mounted: {create}"
        );
        assert!(!create.contains(&format!("{work}/{other}")), "{create}");
        assert!(
            scene
                .home
                .join(".local/share/fogon/work")
                .join(project)
                .is_dir()
        );
    }
}

#[test]
fn each_sandbox_gets_the_gateway_rules_for_itself_only() {
    let scene = scene(&["web", "api"]);
    run(&scene, &["up", "web"]);
    let calls = calls(&scene);
    for rule in ["localhost:47830", "host.docker.internal:47830"] {
        let wanted = format!("policy allow network --sandbox fogon-web {rule}");
        assert!(calls.contains(&wanted), "{calls:?}");
    }
    assert!(
        calls.iter().all(|call| !call.contains("fogon-api")),
        "only the chosen project is touched: {calls:?}"
    );
}

#[test]
fn an_existing_sandbox_is_not_created_again_but_gets_its_rules_back() {
    let scene = scene(&["web"]);
    fs::write(scene.home.join("exists-fogon-web"), "").unwrap();
    let output = run(&scene, &["up"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("exists"));
    let calls = calls(&scene);
    assert!(
        calls.iter().all(|call| !call.starts_with("create ")),
        "{calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|call| call.starts_with("policy allow network --sandbox fogon-web"))
    );
}

#[test]
fn the_github_token_goes_through_stdin_and_the_sandboxes_are_left_running() {
    let scene = scene(&["web"]);
    let dir = scene.home.join(".fogon/sandbox/secrets");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("github-token"), "ghp_dummy_token\n").unwrap();
    run(&scene, &["up"]);
    assert_eq!(
        fs::read_to_string(scene.home.join("secret-stdin")).unwrap(),
        "ghp_dummy_token"
    );
    let calls = calls(&scene);
    assert!(
        calls.iter().all(|call| !call.contains("ghp_dummy_token")),
        "{calls:?}"
    );
    assert!(
        calls.iter().all(|call| !call.starts_with("stop ")),
        "{calls:?}"
    );
}

#[test]
fn down_stops_and_remove_deletes_only_the_named_projects() {
    let scene = scene(&["web", "api"]);
    let stopped = run(&scene, &["down", "web"]);
    assert!(String::from_utf8_lossy(&stopped.stdout).contains("stopped fogon-web"));
    let removed = run(&scene, &["down", "--remove", "api"]);
    assert!(String::from_utf8_lossy(&removed.stdout).contains("removed fogon-api"));
    let calls = calls(&scene);
    assert!(calls.contains(&"stop fogon-web".to_owned()), "{calls:?}");
    assert!(calls.contains(&"rm -f fogon-api".to_owned()), "{calls:?}");
}

#[test]
fn the_commands_of_the_old_daemon_glue_are_gone() {
    let scene = scene(&["web"]);
    for command in ["serve", "bridge", "service", "exec", "relay"] {
        let output = run(&scene, &[command]);
        assert_eq!(output.status.code(), Some(2), "{command}");
    }
}

#[test]
fn a_bad_project_name_is_refused_before_sbx_is_called() {
    let scene = scene(&["web"]);
    let output = run(&scene, &["up", "Not A Name"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(calls(&scene), Vec::<String>::new());
}

#[test]
fn an_existing_sandbox_with_the_old_wide_mount_is_refused_naming_the_recreate_command() {
    let scene = scene(&["web"]);
    fs::write(scene.home.join("exists-fogon-web"), "").unwrap();
    let work = scene.home.join(".local/share/fogon/work");
    fs::write(
        scene.home.join("ls.json"),
        format!(
            r#"[{{"name":"fogon-web","workspaces":["{}"]}}]"#,
            work.display()
        ),
    )
    .unwrap();
    let output = run(&scene, &["up"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("fogon sandbox down --remove web"),
        "{stderr}"
    );
    assert!(stderr.contains("fogon sandbox up web"), "{stderr}");
    assert!(
        calls(&scene).iter().all(|c| !c.starts_with("policy ")),
        "a refused sandbox gets nothing"
    );
    // The project's own folder is what it should hold.
    fs::write(
        scene.home.join("ls.json"),
        format!(
            r#"[{{"name":"fogon-web","workspaces":["{}/web"]}}]"#,
            work.display()
        ),
    )
    .unwrap();
    assert_eq!(run(&scene, &["up"]).status.code(), Some(0));
}
