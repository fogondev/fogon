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

/// A fake `sbx`: `FAKE_LS` is what `ls` prints, `FAKE_POLICY` what `policy ls --wide` prints (the
/// plain `policy ls` is a summary with no rule hosts, as the real one) and
/// `FAKE_CLAUDE` the answer of `exec <sandbox> claude --version` (`fail` fails).
const FAKE_SBX: &str = r#"#!/bin/sh
case "$1" in
  ls) if [ "$2" = --json ] && [ -n "$FAKE_JSON" ]; then printf '%s\n' "$FAKE_JSON"; else printf '%s\n' "$FAKE_LS"; fi ;;
  policy) if [ "$3" = --wide ]; then printf '%s\n' "$FAKE_POLICY"; else echo 'local added sandbox:fogon-web network allow:2'; fi ;;
  exec)
    if [ "$FAKE_CLAUDE" = fail ]; then exit 1; fi
    echo "$FAKE_CLAUDE" ;;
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

const RULES: &str =
    "fogon-web  allow  localhost:47830\nfogon-web  allow  host.docker.internal:47830";

fn doctor(machine: &Machine, env: &[(&str, &str)]) -> Output {
    let mut command = machine.command();
    command.arg("doctor").envs(env.iter().copied());
    command.output().unwrap()
}

fn sbx_env<'a>(
    sbx: &'a str,
    ls: &'a str,
    policy: &'a str,
    claude: &'a str,
) -> Vec<(&'a str, &'a str)> {
    vec![
        ("FOGON_SBX", sbx),
        ("FAKE_LS", ls),
        ("FAKE_POLICY", policy),
        ("FAKE_CLAUDE", claude),
    ]
}

#[test]
fn local_with_a_running_sandbox_a_claude_and_the_gateway_rule_is_healthy() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let env = sbx_env(
        sbx.to_str().unwrap(),
        "NAME AGENT STATUS\nfogon-web claude running",
        RULES,
        "2.1.0 (Claude Code)",
    );
    let run = doctor(&machine, &env);
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{shown}{}", text(&run.stderr));
    assert!(
        shown.contains("orchestrator: local, inside fogond"),
        "{shown}"
    );
    assert!(shown.contains("ok   runtime local"), "{shown}");
    assert!(
        shown.contains("ok   sandbox web: fogon-web, running"),
        "{shown}"
    );
    assert!(
        shown.contains("ok   claude in sandbox web: 2.1.0 (Claude Code)"),
        "{shown}"
    );
    assert!(shown.contains("ok   gateway rule web"), "{shown}");
}

#[test]
fn a_sandbox_that_still_mounts_the_whole_root_fails_and_names_the_recreate_command() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let root = machine.home.path().join(".local/share/fogon/work");
    let wide = format!(
        r#"[{{"name":"fogon-web","workspaces":["{}"]}}]"#,
        root.display()
    );
    let mut env = sbx_env(
        sbx.to_str().unwrap(),
        "NAME AGENT STATUS\nfogon-web claude running",
        RULES,
        "2.1.0",
    );
    env.push(("FAKE_JSON", &wide));
    let run = doctor(&machine, &env);
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(1), "{shown}");
    assert!(
        shown.contains("FAIL mounts of sandbox fogon-web"),
        "{shown}"
    );
    assert!(shown.contains("fogon sandbox up web"), "{shown}");
    // Its own folder only: healthy.
    let own = format!(
        r#"[{{"name":"fogon-web","workspaces":["{}/web"]}}]"#,
        root.display()
    );
    env.pop();
    env.push(("FAKE_JSON", &own));
    assert_eq!(doctor(&machine, &env).status.code(), Some(0));
}

#[test]
fn a_gateway_rule_of_a_sandbox_with_a_longer_name_is_not_this_sandboxs() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let env = sbx_env(
        sbx.to_str().unwrap(),
        "NAME AGENT STATUS\nfogon-web claude running",
        "fogon-web-2  allow  localhost:47830\nfogon-web-2  allow  host.docker.internal:47830",
        "2.1.0",
    );
    let run = doctor(&machine, &env);
    assert!(
        text(&run.stdout).contains("FAIL gateway rule web"),
        "{}",
        text(&run.stdout)
    );
}

#[test]
fn a_project_without_a_sandbox_fails_and_says_how_to_make_it() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let env = sbx_env(sbx.to_str().unwrap(), "NAME AGENT STATUS", "", "x");
    let run = doctor(&machine, &env);
    assert_eq!(run.status.code(), Some(1));
    assert!(
        text(&run.stdout)
            .contains("FAIL sandbox web: the project has no sandbox: run 'fogon sandbox up web'"),
        "{}",
        text(&run.stdout)
    );
}

#[test]
fn a_missing_gateway_rule_or_claude_fails() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let ls = "NAME AGENT STATUS\nfogon-web claude running";
    let no_rule = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), ls, "", "2.1.0"));
    assert_eq!(no_rule.status.code(), Some(1));
    assert!(
        text(&no_rule.stdout).contains("FAIL gateway rule web"),
        "{}",
        text(&no_rule.stdout)
    );
    let no_claude = doctor(&machine, &sbx_env(sbx.to_str().unwrap(), ls, RULES, "fail"));
    assert_eq!(no_claude.status.code(), Some(1));
    assert!(
        text(&no_claude.stdout).contains("FAIL claude in sandbox web"),
        "{}",
        text(&no_claude.stdout)
    );
}

#[test]
fn a_stopped_sandbox_fails() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local", &["web"]);
    let sbx = fake_sbx(&machine);
    let env = sbx_env(
        sbx.to_str().unwrap(),
        "NAME AGENT STATUS\nfogon-web claude stopped",
        RULES,
        "x",
    );
    let run = doctor(&machine, &env);
    assert_eq!(run.status.code(), Some(1));
    assert!(
        text(&run.stdout).contains("is stopped"),
        "{}",
        text(&run.stdout)
    );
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
