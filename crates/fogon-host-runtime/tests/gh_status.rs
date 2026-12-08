//! The `gh` check and `gemini_installed` against shell stubs (FOGO-95).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use fogon_host_runtime::{CliProbe, GhStatus};

fn stub(dir: &Path, name: &str, script: &str) {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn probe(bin: &Path, home: &Path) -> CliProbe {
    CliProbe {
        // Only the stub directory: a real `gh` or `gemini` on the machine (the CI runner has
        // `/usr/bin/gh`) must never be found. The stubs call their tools by absolute path.
        search_path: bin.as_os_str().to_owned(),
        home: Some(home.to_owned()),
        ..CliProbe::default()
    }
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn the_exit_code_is_the_answer_and_the_call_is_exact() {
    let (bin, home, out) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let machine = probe(bin.path(), home.path());
    let missing = machine.gh_status(Duration::from_secs(5));
    assert_eq!(
        missing,
        GhStatus {
            installed: false,
            signed_in: false
        }
    );

    let args = out.path().join("args");
    let env = out.path().join("env");
    stub(
        bin.path(),
        "gh",
        &format!(
            "echo \"$@\" > {args}\n/usr/bin/env > {env}\necho ghp_notatoken\necho ghp_notatoken >&2\nexit \"${{GH_EXIT:-0}}\"",
            args = args.display(),
            env = env.display()
        ),
    );
    let signed = machine.gh_status(Duration::from_secs(5));
    assert_eq!(
        signed,
        GhStatus {
            installed: true,
            signed_in: true
        }
    );
    assert_eq!(
        std::fs::read_to_string(&args).unwrap(),
        "auth status --hostname github.com\n"
    );
    let seen = std::fs::read_to_string(&env).unwrap();
    for line in seen.lines() {
        let name = line.split('=').next().unwrap();
        assert!(
            [
                "HOME",
                "PATH",
                "GH_PROMPT_DISABLED",
                "NO_COLOR",
                "PWD",
                "SHLVL",
                "_",
                "OLDPWD"
            ]
            .contains(&name),
            "unexpected variable {name}"
        );
    }
    assert!(seen.contains("GH_PROMPT_DISABLED=1") && seen.contains("NO_COLOR=1"));

    stub(bin.path(), "gh", "exit 1");
    let signed_out = machine.gh_status(Duration::from_secs(5));
    assert!(signed_out.installed && !signed_out.signed_in);
}

#[test]
fn a_slow_gh_is_killed_with_its_whole_group() {
    let (bin, home, out) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let pids = out.path().join("pids");
    stub(
        bin.path(),
        "gh",
        &format!("/bin/sleep 30 &\necho \"$$ $!\" > {}\nwait", pids.display()),
    );
    let started = std::time::Instant::now();
    let status = probe(bin.path(), home.path()).gh_status(Duration::from_millis(1500));
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(status.installed && !status.signed_in);

    let text = std::fs::read_to_string(&pids).unwrap();
    let (stub_pid, sleep_pid) = text.trim().split_once(' ').unwrap();
    // The stub was waited for (no zombie: `kill -0` succeeds on a zombie), and the `sleep` is gone.
    assert!(!alive(stub_pid), "the stub is still there");
    assert!(!alive(sleep_pid), "the grandchild is still there");
}

#[test]
fn a_gh_only_in_a_relative_entry_is_not_found_and_gemini_follows_the_path() {
    let (bin, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let marker = bin.path().join("ran");
    stub(
        bin.path(),
        "gh",
        &format!("/usr/bin/touch {}", marker.display()),
    );
    let mut machine = probe(bin.path(), home.path());
    machine.search_path = "bin:.:".into();
    assert!(!machine.gh_status(Duration::from_secs(1)).installed);
    assert!(!marker.exists());

    let mut machine = probe(bin.path(), home.path());
    assert!(!machine.gemini_installed());
    stub(
        bin.path(),
        "gemini",
        &format!("/usr/bin/touch {}", marker.display()),
    );
    assert!(machine.gemini_installed());
    machine.search_path = "gemini".into();
    assert!(!machine.gemini_installed());
    assert!(!marker.exists(), "gemini was run");
}

#[test]
fn gh_path_is_the_absolute_gh_that_gh_status_would_run() {
    let (bin, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let machine = probe(bin.path(), home.path());
    assert_eq!(machine.gh_path(), None);
    stub(bin.path(), "gh", "exit 0");
    assert_eq!(machine.gh_path(), Some(bin.path().join("gh")));
    let relative = CliProbe {
        search_path: "relative/dir".into(),
        ..CliProbe::default()
    };
    assert_eq!(relative.gh_path(), None);
}
