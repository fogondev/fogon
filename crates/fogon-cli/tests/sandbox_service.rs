//! `fogon sandbox service`: `fogon sandbox serve` as the user's launchd agent, so the brigade's
//! runtime (D82) starts at login and comes back when it stops.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Scene {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    calls: PathBuf,
    launchctl: PathBuf,
}

/// A home and a `launchctl` that records its arguments, one call per line.
fn scene() -> Scene {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let calls = home.join("launchctl.calls");
    let launchctl = home.join("launchctl");
    fs::write(
        &launchctl,
        format!("#!/bin/sh\necho \"$*\" >> '{}'\n", calls.display()),
    )
    .unwrap();
    fs::set_permissions(&launchctl, fs::Permissions::from_mode(0o755)).unwrap();
    Scene {
        _tmp: tmp,
        home,
        calls,
        launchctl,
    }
}

fn fogon(scene: &Scene, args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(args)
        .env("HOME", &scene.home)
        .env("FOGON_LAUNCHCTL", &scene.launchctl)
        .env("PATH", "/opt/homebrew/bin:/usr/bin:/bin&more")
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn plist(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents/dev.fogon.sandbox.plist")
}

fn uid() -> String {
    let out = Command::new("id").arg("-u").output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn install_writes_the_agent_and_loads_it_again() {
    let s = scene();
    let (code, stdout, stderr) = fogon(&s, &["sandbox", "service", "install"]);
    assert_eq!(code, Some(0), "{stderr}");
    let text = fs::read_to_string(plist(&s.home)).unwrap();
    let exe = fs::canonicalize(env!("CARGO_BIN_EXE_fogon")).unwrap();
    for expected in [
        "<string>dev.fogon.sandbox</string>".to_owned(),
        format!("<string>{}</string>", exe.display()),
        "<string>sandbox</string>".to_owned(),
        "<string>serve</string>".to_owned(),
        "<key>RunAtLoad</key>".to_owned(),
        "<key>KeepAlive</key>".to_owned(),
        // The PATH it was installed with, so launchd finds sbx, multica and docker; escaped.
        "<string>/opt/homebrew/bin:/usr/bin:/bin&amp;more</string>".to_owned(),
        format!(
            "<string>{}/.fogon/sandbox/serve.log</string>",
            s.home.display()
        ),
    ] {
        assert!(text.contains(&expected), "{expected} not in {text}");
    }
    assert!(!text.contains("--file"), "{text}");
    let target = format!("gui/{}", uid());
    let calls = fs::read_to_string(&s.calls).unwrap();
    assert_eq!(
        calls,
        format!(
            "bootout {target}/dev.fogon.sandbox\nbootstrap {target} {}\n",
            plist(&s.home).display()
        )
    );
    assert!(stdout.contains("serve.log"), "{stdout}");
}

#[test]
fn install_keeps_the_configuration_file_it_was_given() {
    let s = scene();
    let file = s.home.join("other.yaml");
    let (code, _, stderr) = fogon(
        &s,
        &[
            "sandbox",
            "--file",
            file.to_str().unwrap(),
            "service",
            "install",
        ],
    );
    assert_eq!(code, Some(0), "{stderr}");
    let text = fs::read_to_string(plist(&s.home)).unwrap();
    assert!(
        text.contains(&format!(
            "<string>--file</string>\n\t\t<string>{}</string>",
            file.display()
        )),
        "{text}"
    );
}

#[test]
fn uninstall_unloads_and_removes_the_agent() {
    let s = scene();
    assert_eq!(fogon(&s, &["sandbox", "service", "install"]).0, Some(0));
    fs::remove_file(&s.calls).unwrap();
    let (code, stdout, stderr) = fogon(&s, &["sandbox", "service", "uninstall"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(!plist(&s.home).exists());
    assert_eq!(
        fs::read_to_string(&s.calls).unwrap(),
        format!("bootout gui/{}/dev.fogon.sandbox\n", uid())
    );
    assert!(stdout.contains("removed"), "{stdout}");
    // Again: nothing left to remove, and that is no error.
    let (code, stdout, _) = fogon(&s, &["sandbox", "service", "uninstall"]);
    assert_eq!(code, Some(0));
    assert!(stdout.contains("not installed"), "{stdout}");
}

/// launchd stops the agent with SIGTERM: `serve` passes it to the Multica daemon and ends with it,
/// so no daemon is left running without its bridge.
#[test]
fn serve_ends_the_daemon_when_it_is_told_to_stop() {
    let s = scene();
    let fogon_mcp = Path::new(env!("CARGO_BIN_EXE_fogon")).with_file_name("fogon-mcp");
    assert!(
        fogon_mcp.exists(),
        "{} is missing: build the workspace (`cargo build --workspace`)",
        fogon_mcp.display()
    );
    let state = s.home.join(".fogon/sandbox");
    fs::create_dir_all(state.join("bin")).unwrap();
    fs::write(state.join("bridge.json"), r#"{"tok":"developer"}"#).unwrap();
    fs::write(state.join("bin/claude"), "#!/bin/sh\n").unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    fs::write(
        s.home.join(".fogon/sandbox.yaml"),
        format!("bridge_port: {port}\n"),
    )
    .unwrap();
    let pid_file = s.home.join("daemon.pid");
    let daemon = s.home.join("multica");
    fs::write(
        &daemon,
        format!(
            "#!/bin/sh\ntrap 'exit 0' TERM\necho $$ > '{}'\nwhile :; do sleep 1; done\n",
            pid_file.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&daemon, fs::Permissions::from_mode(0o755)).unwrap();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["sandbox", "serve"])
        .env("HOME", &s.home)
        .env("FOGON_MULTICA", &daemon)
        .env("FOGON_MEMORY_PATH", s.home.join(".fogon/brasa/memory.db"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while !pid_file.exists() {
        assert!(started.elapsed().as_secs() < 20, "the daemon never started");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    let daemon_pid = fs::read_to_string(&pid_file).unwrap().trim().to_owned();
    let sent = Command::new("kill")
        .args(["-TERM", &serve.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let stopping = std::time::Instant::now();
    let status = loop {
        if let Some(status) = serve.try_wait().unwrap() {
            break status;
        }
        if stopping.elapsed().as_secs() > 20 {
            let _ = serve.kill();
            panic!("serve did not end after SIGTERM");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let alive = Command::new("kill")
        .args(["-0", &daemon_pid])
        .status()
        .unwrap()
        .success();
    if alive {
        let _ = Command::new("kill").args(["-KILL", &daemon_pid]).status();
    }
    assert!(!alive, "the daemon outlived serve");
    assert_eq!(status.code(), Some(143), "{status}");
}
