//! `fogon doctor`: the orchestrator, its runtime and each project's sandbox. Local mode needs no
//! server; the `sbx` facts come from a fake `sbx` binary.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod support;

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Output;

use support::{Machine, Server, text};

/// A fake `sbx`: `FAKE_JSON` is what `ls --json` prints (the pair sandboxes and their mounts) and
/// `FAKE_TEMPLATE` what `template ls` prints.
const FAKE_SBX: &str = r#"#!/bin/sh
case "$1" in
  ls) if [ "$2" = --json ]; then printf '%s\n' "$FAKE_JSON"; else printf 'NAME AGENT STATUS\n'; fi ;;
  template) printf '%s\n' "$FAKE_TEMPLATE" ;;
esac
exit 0
"#;

fn write_factory(machine: &Machine, orchestrator: &str, projects: &[&str]) {
    let dir = machine.home.path().join(".fogon");
    fs::create_dir_all(&dir).unwrap();
    let mut yaml = format!(
        "orchestrator:\n  {orchestrator}\nproviders: [claude-code]\nagent_profiles:\n  - name: default\n    provider: claude-code\nprojects:\n"
    );
    if projects.is_empty() {
        yaml.push_str("  []\n");
    }
    for name in projects {
        let _ = write!(
            yaml,
            "  - name: {name}\n    agent_profile: default\n    repos:\n      - url: https://github.com/acme/{name}\n        home: true\n"
        );
    }
    if !projects.is_empty() {
        yaml.push_str("memory:\n  repo: https://github.com/acme/memory\n");
    }
    fs::write(dir.join("factory.yaml"), yaml).unwrap();
}

fn fake_sbx(machine: &Machine) -> PathBuf {
    let path = machine.home.path().join("sbx");
    fs::write(&path, FAKE_SBX).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn doctor(machine: &Machine, env: &[(&str, &str)]) -> Output {
    let mut command = machine.command();
    command.arg("doctor").envs(env.iter().copied());
    command.output().unwrap()
}

const TEMPLATE: &str = "REPOSITORY TAG\nfogon-sandbox dev";

/// The name the runtime gives to the sandbox of `web`.
fn pair_name() -> String {
    fogon_launcher::sandbox_name::pair_sandbox_name("fogon-", "default", "claude", "web")
}

fn work_root(machine: &Machine) -> String {
    machine
        .home
        .path()
        .join(".local/share/fogon/work")
        .display()
        .to_string()
}

fn sbx_env<'a>(sbx: &'a str, json: &'a str, template: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("FOGON_SBX", sbx),
        ("FAKE_JSON", json),
        ("FAKE_TEMPLATE", template),
    ]
}

#[test]
fn a_pair_sandbox_that_mounts_only_its_project_and_the_template_make_it_healthy() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let json = format!(
        r#"[{{"name":"{}","workspaces":["{}/web"]}}]"#,
        pair_name(),
        work_root(&machine)
    );
    let run = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), &json, TEMPLATE));
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{shown}{}", text(&run.stderr));
    assert!(shown.contains("ok   runtime local"), "{shown}");
    assert!(
        shown.contains("ok   sandboxes: template fogon-sandbox:dev"),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("ok   sandbox {}", pair_name())),
        "{shown}"
    );
    assert!(!shown.contains("FAIL"), "{shown}");
}

#[test]
fn no_sandbox_at_all_is_healthy_because_the_runtime_makes_them_on_demand() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let run = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), "[]", TEMPLATE));
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{shown}");
    assert!(!shown.contains("fogon sandbox up"), "{shown}");
}

#[test]
fn a_missing_template_fails_and_says_to_build_it() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let run = doctor(
        &machine,
        &sbx_env(sbx.to_str().unwrap(), "[]", "REPOSITORY TAG"),
    );
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(1), "{shown}");
    assert!(shown.contains("FAIL sandboxes: "), "{shown}");
    assert!(shown.contains("fogon sandbox build"), "{shown}");
}

#[test]
fn a_pair_sandbox_mounting_two_projects_fails_and_says_to_remove_it() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web", "api"]);
    let sbx = fake_sbx(&machine);
    let root = work_root(&machine);
    let json = format!(
        r#"[{{"name":"{}","workspaces":["{root}/web","{root}/api"]}}]"#,
        pair_name()
    );
    let run = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), &json, TEMPLATE));
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(1), "{shown}");
    assert!(
        shown.contains(&format!("FAIL sandbox {}", pair_name())),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("sbx rm {}", pair_name())),
        "{shown}"
    );
    // The whole root is as wrong.
    let wide = format!(r#"[{{"name":"{}","workspaces":["{root}"]}}]"#, pair_name());
    let run = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), &wide, TEMPLATE));
    assert_eq!(run.status.code(), Some(1), "{}", text(&run.stdout));
}

#[test]
fn an_old_per_project_sandbox_is_a_note_not_a_failure() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let json = format!(
        r#"[{{"name":"fogon-web","workspaces":["{}/web"]}}]"#,
        work_root(&machine)
    );
    let run = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), &json, TEMPLATE));
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{shown}");
    assert!(
        shown.contains(
            "fogon-web is no longer used since D149: remove it with `fogon sandbox down --remove web`"
        ),
        "{shown}"
    );
    assert!(!shown.contains("FAIL"), "{shown}");
}

#[test]
fn without_sbx_the_sandbox_checks_are_skipped_with_the_reason() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let run = doctor(&machine, &[("FOGON_SBX", "/no/such/sbx")]);
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{shown}");
    assert!(
        shown.contains("skip sandboxes: sbx is not available"),
        "{shown}"
    );
}

#[test]
fn the_host_launcher_checks_the_provider_cli_of_this_machine() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local\n  runtime:\n    launcher: host", &[]);
    let empty = tempfile::tempdir().unwrap();
    let mut command = machine.command();
    command.arg("doctor").env("PATH", empty.path());
    let run = command.output().unwrap();
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(1), "{shown}");
    assert!(
        shown.contains("skip sandboxes: the host launcher"),
        "{shown}"
    );
    assert!(shown.contains("FAIL host claude-code CLI"), "{shown}");
}

#[test]
fn a_remote_orchestrator_is_checked_with_the_stored_token() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    write_factory(
        &machine,
        &format!("mode: remote\n  url: {}", server.url),
        &["web"],
    );
    machine.run(&["login", "--token-stdin"], &format!("{}\n", server.admin));
    let run = doctor(&machine, &[]);
    let shown = text(&run.stdout);
    assert!(shown.contains("orchestrator: 127.0.0.1:"), "{shown}");
    assert!(shown.contains("credentials: token from"), "{shown}");
    assert!(shown.contains("ok   orchestrator: version"), "{shown}");
    assert!(shown.contains("FAIL runtime for claude-code"), "{shown}");
    assert!(shown.contains("skip sandboxes"), "{shown}");
    assert!(!shown.contains(&server.admin));
    assert_eq!(run.status.code(), Some(1));
}

#[test]
fn a_remote_orchestrator_without_a_token_points_at_login() {
    let machine = Machine::new();
    write_factory(&machine, "mode: remote\n  url: http://127.0.0.1:9", &[]);
    let run = doctor(&machine, &[]);
    assert_eq!(run.status.code(), Some(1));
    assert!(
        text(&run.stderr).contains("fogon login"),
        "{}",
        text(&run.stderr)
    );
}

#[test]
fn an_unreachable_remote_orchestrator_fails_the_orchestrator_check() {
    let machine = Machine::new();
    write_factory(&machine, "mode: remote\n  url: http://127.0.0.1:9", &[]);
    let run = doctor(&machine, &[("FOGON_ORCHESTRATOR_TOKEN", "t0ken-value")]);
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(1), "{shown}");
    assert!(shown.contains("FAIL orchestrator:"), "{shown}");
    assert!(
        shown.contains("credentials: token from environment variable FOGON_ORCHESTRATOR_TOKEN"),
        "{shown}"
    );
    assert!(!shown.contains("t0ken-value"));
}
