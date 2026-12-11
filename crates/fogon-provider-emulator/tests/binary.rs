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
        {"args":["a"],"env":{"CLAUDE_CONFIG_DIR":{"suffix":"/web/claude"}},"stderr":"no\n","exit":1},
        {"args":["a"],"env":{"CLAUDE_CONFIG_DIR":{"equals":"/x"}},"stdout":"eq\n","exit":0},
        {"args":["a"],"env":{"CLAUDE_CONFIG_DIR":{"unset":true}},"stdout":"unset\n","exit":3},
        {"args":["a"],"stdout":"any\n","exit":0}]}"#,
    );
    let o = run(
        BIN,
        Some(&s),
        &["a"],
        &[("CLAUDE_CONFIG_DIR", "/r/web/claude")],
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
fn args_contain_matches_in_any_position_and_the_first_rule_wins() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(
        &dir,
        r#"{"version":1,"rules":[
        {"args_contain":["--resume","dead"],"stdout":"resume dead\n","exit":1},
        {"args_contain":["-p"],"stdout":"any turn\n","exit":0}]}"#,
    );
    let o = run(BIN, Some(&s), &["-p", "--resume", "dead", "--verbose"], &[]);
    assert_eq!(
        (o.status.code(), text(&o.stdout).as_str()),
        (Some(1), "resume dead\n")
    );
    let o = run(BIN, Some(&s), &["--verbose", "-p"], &[]);
    assert_eq!(text(&o.stdout), "any turn\n");
    let o = run(BIN, Some(&s), &["--resume", "alive"], &[]);
    assert_eq!(o.status.code(), Some(97), "-p is missing");
}

#[test]
fn a_rule_needs_args_or_args_contain() {
    let dir = tempfile::tempdir().expect("dir");
    let s = script(&dir, r#"{"version":1,"rules":[{"exit":0}]}"#);
    let o = run(BIN, Some(&s), &[], &[]);
    assert_eq!(o.status.code(), Some(98));
    assert!(text(&o.stderr).contains("needs args or args_contain"));
}

#[test]
fn bad_scripts_exit_98() {
    let dir = tempfile::tempdir().expect("dir");
    let unset = run(BIN, None, &[], &[]);
    assert_eq!(unset.status.code(), Some(98));
    assert_eq!(
        text(&unset.stderr),
        format!(
            "fogon-provider-emulator: FOGON_PROVIDER_EMULATOR_SCRIPT is not set and no fogon-provider-emulator.json next to {BIN}\n"
        )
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

#[cfg(unix)]
#[test]
fn the_script_is_found_next_to_the_invoked_path() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("fogon-provider-emulator.json"),
        r#"{"version":1,"rules":[{"args":["--version"],"stdout":"sibling\n","exit":0}]}"#,
    )
    .expect("write");
    let link = dir.path().join("claude");
    std::os::unix::fs::symlink(BIN, &link).expect("symlink");
    let o = run(link.to_str().expect("utf8"), None, &["--version"], &[]);
    assert_eq!(text(&o.stdout), "sibling\n");

    // The variable wins over the sibling file.
    let other_dir = tempfile::tempdir().expect("dir");
    let other = script(
        &other_dir,
        r#"{"version":1,"rules":[{"args":["--version"],"stdout":"variable\n","exit":0}]}"#,
    );
    let o = run(
        link.to_str().expect("utf8"),
        Some(&other),
        &["--version"],
        &[],
    );
    assert_eq!(text(&o.stdout), "variable\n");

    // Neither: the extended message.
    let empty = tempfile::tempdir().expect("dir");
    let lonely = empty.path().join("claude");
    std::os::unix::fs::symlink(BIN, &lonely).expect("symlink");
    let o = run(lonely.to_str().expect("utf8"), None, &["--version"], &[]);
    assert_eq!(o.status.code(), Some(98));
    assert!(text(&o.stderr).contains("and no fogon-provider-emulator.json next to /"));
}

#[test]
fn example_scripts_answer_like_the_real_cli() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let project = examples.join("claude-project.json");
    let o = run(BIN, Some(&project), &["--version"], &[]);
    assert_eq!(text(&o.stdout), "2.1.337 (Claude Code)\n");
    let dir = [("CLAUDE_CONFIG_DIR", "/t/stations/web/claude")];
    let with_token = [dir[0], ("CLAUDE_CODE_OAUTH_TOKEN", "t")];
    let o = run(BIN, Some(&project), &["auth", "status"], &with_token);
    assert_eq!(o.status.code(), Some(0));
    assert!(text(&o.stdout).contains(r#""authMethod": "oauth_token""#));
    let o = run(BIN, Some(&project), &["auth", "status"], &dir);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stdout).contains(r#""loggedIn": false"#));

    let mixed = examples.join("claude-mixed.json");
    let status = |role: &str, token: bool| {
        let config = format!("/t/stations/{role}/claude");
        let mut envs = vec![("CLAUDE_CONFIG_DIR", config.as_str())];
        if token {
            envs.push(("CLAUDE_CODE_OAUTH_TOKEN", "t"));
        }
        let o = run(BIN, Some(&mixed), &["auth", "status"], &envs);
        (o.status.code(), text(&o.stdout))
    };
    assert_eq!(status("web", true).0, Some(1));
    assert_eq!(status("fogon", true).0, Some(0));
    let (code, stdout) = status("fogon", false);
    assert_eq!(code, Some(0));
    assert!(stdout.contains("claude.ai"));
    assert_eq!(status("docs", false).0, Some(1));
}

/// The test emulators: dev and test tools, never part of a product binary (D48).
const EMULATORS: [&str; 3] = [
    "fogon-provider-emulator",
    "fogon-agent-cli-emulator",
    "fogon-multica-emulator",
];

/// One line per workspace package that depends on an emulator other than as a dev dependency.
///
/// Reads `cargo metadata --no-deps`: the dependency's real package name (so a rename does not
/// hide it), its kind, and the entries a member inherits from `[workspace.dependencies]` are
/// already resolved there.
fn emulator_violations(metadata: &serde_json::Value) -> Vec<String> {
    let mut found = Vec::new();
    for package in metadata["packages"].as_array().expect("packages") {
        for dependency in package["dependencies"].as_array().expect("dependencies") {
            let name = dependency["name"].as_str().expect("name");
            // `null` is a normal dependency, `"build"` a build dependency.
            let kind = dependency["kind"].as_str().unwrap_or("normal");
            if EMULATORS.contains(&name) && kind != "dev" {
                found.push(format!(
                    "{} has a {kind} dependency on {name}",
                    package["name"].as_str().expect("package name")
                ));
            }
        }
    }
    found
}

#[test]
fn is_not_a_normal_dependency_of_any_crate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root");
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .current_dir(root)
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(emulator_violations(&metadata), Vec::<String>::new());
}

#[test]
fn the_dependency_check_sees_renames_workspace_entries_and_build_dependencies() {
    // As `cargo metadata` reports them: `name` is the real package even when renamed, and a
    // `x.workspace = true` entry is already resolved in the member.
    let metadata = serde_json::json!({"packages": [
        {"name": "renamed", "dependencies": [
            {"name": "fogon-provider-emulator", "rename": "emu", "kind": null}]},
        {"name": "inherited", "dependencies": [
            {"name": "fogon-multica-emulator", "rename": null, "kind": null}]},
        {"name": "builder", "dependencies": [
            {"name": "fogon-agent-cli-emulator", "rename": null, "kind": "build"}]},
        {"name": "fine", "dependencies": [
            {"name": "fogon-provider-emulator", "rename": null, "kind": "dev"},
            {"name": "serde", "rename": null, "kind": null}]},
    ]});
    assert_eq!(
        emulator_violations(&metadata),
        [
            "renamed has a normal dependency on fogon-provider-emulator",
            "inherited has a normal dependency on fogon-multica-emulator",
            "builder has a build dependency on fogon-agent-cli-emulator",
        ]
    );
}
