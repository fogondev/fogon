//! The binary as a user runs it (AC 10-16 of FOGO-54).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::Path;
use std::process::{Command, Output};
use std::time::Instant;

const BIN: &str = env!("CARGO_BIN_EXE_fogon-provider-emulator");

fn run(bin: &str, script: Option<&Path>, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .env_remove("FOGON_PROVIDER_EMULATOR_SCRIPT")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CLAUDE_CODE_OAUTH_TOKEN");
    if let Some(s) = script {
        cmd.env("FOGON_PROVIDER_EMULATOR_SCRIPT", s);
    }
    cmd.envs(envs.iter().copied()).output().expect("spawn")
}

fn script(dir: &tempfile::TempDir, body: &str) -> std::path::PathBuf {
    let path = dir.path().join("script.json");
    std::fs::write(&path, body).expect("write");
    path
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn answers_from_the_first_rule() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(
        &dir,
        r#"{"version":1,"rules":[{"args":["--version"],"stdout":"2.1.3 (Claude Code)\n","exit":0}]}"#,
    );
    let o = run(BIN, Some(&s), &["--version"], &[]);
    assert_eq!(text(&o.stdout), "2.1.3 (Claude Code)\n");
    assert_eq!(o.status.code(), Some(0));
}

#[test]
fn env_conditions_and_first_match_wins() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(
        &dir,
        r#"{"version":1,"rules":[
        {"args":["a"],"env":{"CLAUDE_CONFIG_DIR":{"suffix":"/ciso/claude"}},"stderr":"no\n","exit":1},
        {"args":["a"],"env":{"CLAUDE_CONFIG_DIR":{"equals":"/x"}},"stdout":"eq\n","exit":0},
        {"args":["a"],"env":{"CLAUDE_CONFIG_DIR":{"unset":true}},"stdout":"unset\n","exit":3},
        {"args":["a"],"stdout":"any\n","exit":0}]}"#,
    );
    let o = run(
        BIN,
        Some(&s),
        &["a"],
        &[("CLAUDE_CONFIG_DIR", "/r/ciso/claude")],
    );
    assert_eq!((o.status.code(), text(&o.stderr)), (Some(1), "no\n".into()));
    let o = run(BIN, Some(&s), &["a"], &[("CLAUDE_CONFIG_DIR", "/x")]);
    assert_eq!(text(&o.stdout), "eq\n");
    let o = run(BIN, Some(&s), &["a"], &[]);
    assert_eq!(
        (o.status.code(), text(&o.stdout)),
        (Some(3), "unset\n".into())
    );
    let o = run(BIN, Some(&s), &["a"], &[("CLAUDE_CONFIG_DIR", "/other")]);
    assert_eq!(text(&o.stdout), "any\n");
}

#[test]
fn args_match_exactly() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(
        &dir,
        r#"{"version":1,"rules":[{"args":["auth","status"],"exit":0}]}"#,
    );
    let o = run(BIN, Some(&s), &["auth"], &[]);
    assert_eq!(o.status.code(), Some(97));
    assert_eq!(
        text(&o.stderr),
        "fogon-provider-emulator: no rule for [\"auth\"]\n"
    );
}

#[test]
fn bad_scripts_exit_98() {
    let dir = tempfile::tempdir().expect("dir");
    let unset = run(BIN, None, &[], &[]);
    assert_eq!(unset.status.code(), Some(98));
    assert_eq!(
        text(&unset.stderr),
        "fogon-provider-emulator: FOGON_PROVIDER_EMULATOR_SCRIPT is not set\n"
    );
    let missing = run(BIN, Some(&dir.path().join("nope.json")), &[], &[]);
    assert_eq!(missing.status.code(), Some(98));
    let bodies = [
        "not json",
        r#"{"version":1,"rules":[],"extra":1}"#,
        r#"{"version":2,"rules":[]}"#,
        r#"{"version":1,"rules":[{"args":[],"sleep_ms":60001,"exit":0}]}"#,
        r#"{"version":1,"log":"rel.jsonl","rules":[]}"#,
        r#"{"version":1,"rules":[{"args":[],"exit":256}]}"#,
        r#"{"version":1,"rules":[{"args":[],"env":{"A":{}},"exit":0}]}"#,
    ];
    for body in bodies {
        let s = script(&dir, body);
        let o = run(BIN, Some(&s), &[], &[]);
        assert_eq!(o.status.code(), Some(98), "{body}");
        assert!(
            text(&o.stderr).starts_with("fogon-provider-emulator: bad script: "),
            "{body}"
        );
    }
}

#[test]
fn sleep_delays_the_answer() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(
        &dir,
        r#"{"version":1,"rules":[{"args":[],"sleep_ms":300,"exit":0}]}"#,
    );
    let start = Instant::now();
    run(BIN, Some(&s), &[], &[]);
    assert!(start.elapsed().as_millis() >= 300);
}

#[test]
fn log_never_holds_the_token() {
    let dir = tempfile::tempdir().expect("dir");
    let log = dir.path().join("log.jsonl");
    let s = script(
        &dir,
        &format!(
            r#"{{"version":1,"log":{:?},"rules":[{{"args":["auth","status"],"exit":0}}]}}"#,
            log.to_str().expect("utf8")
        ),
    );
    let envs = [
        ("CLAUDE_CODE_OAUTH_TOKEN", "sk-secret-value"),
        ("CLAUDE_CONFIG_DIR", "/c"),
    ];
    run(BIN, Some(&s), &["auth", "status"], &envs);
    run(BIN, Some(&s), &["other"], &[]);
    let content = std::fs::read_to_string(&log).expect("log");
    assert!(!content.contains("sk-secret-value"));
    let lines: Vec<serde_json::Value> = content
        .lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["args"], serde_json::json!(["auth", "status"]));
    assert_eq!(lines[0]["config_dir"], "/c");
    assert_eq!(lines[0]["oauth_token_set"], true);
    assert_eq!(lines[0]["rule"], 0);
    assert_eq!(lines[1]["config_dir"], serde_json::Value::Null);
    assert_eq!(lines[1]["oauth_token_set"], false);
    assert_eq!(lines[1]["rule"], serde_json::Value::Null);
}

#[cfg(unix)]
#[test]
fn works_through_a_symlink_named_claude() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(
        &dir,
        r#"{"version":1,"rules":[{"args":["--version"],"stdout":"v\n","exit":0}]}"#,
    );
    let link = dir.path().join("claude");
    std::os::unix::fs::symlink(BIN, &link).expect("symlink");
    let o = run(link.to_str().expect("utf8"), Some(&s), &["--version"], &[]);
    assert_eq!(text(&o.stdout), "v\n");
}

#[test]
fn example_script_is_valid() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/claude-brigade.json");
    let o = run(BIN, Some(&example), &["--version"], &[]);
    assert_eq!(text(&o.stdout), "2.1.3 (Claude Code)\n");
    let ciso = [("CLAUDE_CONFIG_DIR", "/t/roles/ciso/claude")];
    let o = run(BIN, Some(&example), &["auth", "status"], &ciso);
    assert_eq!(o.status.code(), Some(1));
    let dev = [("CLAUDE_CONFIG_DIR", "/t/roles/developer/claude")];
    let o = run(BIN, Some(&example), &["auth", "status"], &dev);
    assert_eq!(o.status.code(), Some(0));
}

#[test]
fn is_not_a_normal_dependency_of_any_crate() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir");
    for entry in std::fs::read_dir(crates).expect("read") {
        let manifest = entry.expect("entry").path().join("Cargo.toml");
        let Ok(content) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let mut section = String::new();
        for line in content.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line.to_string();
            } else if line.starts_with("fogon-provider-emulator") && section != "[package]" {
                assert!(
                    section.contains("dev-dependencies"),
                    "{} lists the emulator in {section}",
                    manifest.display()
                );
            }
        }
    }
}
