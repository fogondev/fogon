//! `fogon permissions install` and `check` as a person runs them, on temporary directories.

// Test code may panic; the skip reason is printed on purpose (the spec asks for it).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn fogon(args: &[&str], home: Option<&Path>) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command.args(args).env_remove("HOME");
    if let Some(home) = home {
        command.env("HOME", home);
    }
    let output = command.output().unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A temporary home and a root-owned guard; `None` when run as root.
fn setup() -> Option<(tempfile::TempDir, PathBuf, String)> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    if fs::metadata(&home).unwrap().uid() == 0 {
        println!("skipped: running as root, the guard would count as owned by the installer");
        return None;
    }
    let guard = Path::new("/bin/ls").canonicalize().unwrap();
    Some((tmp, home, guard.to_str().unwrap().to_owned()))
}

#[test]
fn install_then_check_with_the_default_directory() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let run = fogon(
        &[
            "permissions",
            "install",
            "--guard",
            &guard,
            "--stack-commands",
            "node,npm,cargo",
        ],
        Some(&home),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let dir = home.join(".fogon");
    assert!(
        run.stdout
            .contains(&format!("installed into {}", dir.display()))
    );
    assert!(
        run.stdout
            .contains(&format!("wrote {}", dir.join("permissions.json").display()))
    );
    assert!(run.stdout.contains(&format!(
        "hook: {guard} guard --policy {}/roles/chief-of-staff/policy.json",
        dir.display()
    )));
    assert!(dir.join("roles/developer/claude/settings.json").is_file());
    assert_eq!(run.stderr, "");

    let check = fogon(&["permissions", "check"], Some(&home));
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    assert!(
        check.stdout.starts_with("ok: permissions match fogon "),
        "{}",
        check.stdout
    );

    fs::write(dir.join("roles/ciso/policy.json"), "{}").unwrap();
    let check = fogon(
        &["permissions", "check", "--dir", dir.to_str().unwrap()],
        None,
    );
    assert_eq!(check.code, Some(1));
    assert!(check.stderr.contains("differs "), "{}", check.stderr);
    assert_eq!(check.stdout, "");
}

/// Installs with a factory file holding `extra` and returns the generated developer settings.
fn settings_with_factory(extra: &str) -> Option<String> {
    let (_tmp, home, guard) = setup()?;
    let config = home.join("factory.yaml");
    fs::write(
        &config,
        format!(
            "orchestrator:\n  type: multica\n  url: https://multica.example.com\n  token: ${{MULTICA_API_TOKEN}}\n  workspace: ws\n{extra}"
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap()])
        .args(["permissions", "install", "--guard", &guard])
        .env("HOME", &home)
        .env("MULTICA_API_TOKEN", "t")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    Some(fs::read_to_string(home.join(".fogon/roles/developer/claude/settings.json")).unwrap())
}

#[test]
fn attribution_is_on_by_default_and_a_factory_key_turns_it_off() {
    if let Some(settings) = settings_with_factory("") {
        assert!(
            settings.contains("Co-authored-by: fogondev-agent <"),
            "{settings}"
        );
        assert!(settings.contains("Built with [Fogón](https://fogon.dev)"));
        assert!(settings.contains("Co-Authored-By: Claude <noreply@anthropic.com>"));
        assert!(settings.contains("Generated with [Claude Code](https://claude.com/claude-code)"));
    }
    if let Some(settings) = settings_with_factory("attribution: true\n") {
        assert!(settings.contains("fogondev-agent"));
    }
    if let Some(settings) = settings_with_factory("attribution: false\n") {
        assert!(!settings.contains("attribution"), "{settings}");
        assert!(!settings.contains("fogondev-agent"));
    }
}

#[test]
fn install_without_a_factory_file_keeps_attribution_on() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let missing = home.join("none.yaml");
    let run = fogon(
        &[
            "--config",
            missing.to_str().unwrap(),
            "permissions",
            "install",
            "--guard",
            &guard,
        ],
        Some(&home),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let settings =
        fs::read_to_string(home.join(".fogon/roles/developer/claude/settings.json")).unwrap();
    assert!(settings.contains("Built with [Fogón](https://fogon.dev)"));
}

#[test]
fn install_refuses_a_bad_stack_command_before_writing() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let dir = home.join("out");
    for (list, message) in [
        ("node,sudo", "stack command not allowed: sudo"),
        ("fogon", "stack command not allowed: fogon"),
        ("bash", "stack command not allowed: bash"),
        ("No De", "stack command invalid: No De"),
    ] {
        let run = fogon(
            &[
                "permissions",
                "install",
                "--dir",
                dir.to_str().unwrap(),
                "--guard",
                &guard,
                "--stack-commands",
                list,
            ],
            None,
        );
        assert_eq!(run.code, Some(1), "{list}");
        assert!(run.stderr.contains(message), "{list}: {}", run.stderr);
        assert!(!dir.exists(), "{list}");
    }
}

#[test]
fn install_refuses_the_running_binary_as_guard_and_a_relative_dir() {
    let Some((_tmp, home, _guard)) = setup() else {
        return;
    };
    let dir = home.join("out");
    // Without `--guard` the guard is this very binary, which the installing user owns.
    let run = fogon(
        &["permissions", "install", "--dir", dir.to_str().unwrap()],
        None,
    );
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("unsafe guard"), "{}", run.stderr);
    assert!(!dir.exists());

    let run = fogon(&["permissions", "install", "--dir", "relative"], None);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("must be an absolute path"),
        "{}",
        run.stderr
    );
}

#[test]
fn without_home_and_dir_both_commands_ask_for_dir() {
    for command in ["install", "check"] {
        let run = fogon(&["permissions", command], None);
        assert_eq!(run.code, Some(1));
        assert!(
            run.stderr
                .contains("--dir is required when HOME is not set"),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn check_without_an_install_names_the_missing_manifest() {
    let Some((_tmp, home, _guard)) = setup() else {
        return;
    };
    let run = fogon(
        &["permissions", "check", "--dir", home.to_str().unwrap()],
        None,
    );
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.stderr.trim(),
        format!("manifest: missing {}/permissions.json", home.display())
    );
}
