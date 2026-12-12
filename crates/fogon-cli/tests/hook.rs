//! `fogon hook stop` as Claude Code runs it on `Stop`: event on stdin, exit code 2 plus stderr to
//! block, exit 0 to let the agent stop (S8, T4.2).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::io::{Read, Write};
use std::process::{Command, Stdio};

struct Run {
    code: Option<i32>,
    stderr: String,
}

fn stop(config: &std::path::Path, cwd: &std::path::Path) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["hook", "stop", "--config"])
        .arg(config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    let input = serde_json::json!({"cwd": cwd, "stop_hook_active": false}).to_string();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    Run {
        code: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A gateway that answers every report with `delivered`, and keeps what it was sent.
/// Serves the two requests of a hook run (`running`, then the report).
fn gateway(delivered: bool) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let handle = std::thread::spawn(move || {
        let mut seen = Vec::new();
        listener.set_nonblocking(false).unwrap();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = [0_u8; 8192];
            let n = stream.read(&mut raw).unwrap();
            seen.push(String::from_utf8_lossy(&raw[..n]).into_owned());
            let body = format!("{{\"delivered\":{delivered}}}");
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
        seen
    });
    (url, handle)
}

fn config(dir: &std::path::Path, url: &str, scripts: &[&str]) -> std::path::PathBuf {
    let state = dir.join("state.json");
    std::fs::write(&state, r#"{"blocks":0,"nudged":false}"#).unwrap();
    let path = dir.join("stop.json");
    let text = serde_json::json!({
        "run": "RUN-1", "gateway_url": url, "secret": "s3cret", "scripts": scripts,
        "max_blocks": 5, "state_path": state,
    });
    std::fs::write(&path, text.to_string()).unwrap();
    path
}

#[test]
fn a_failing_script_exits_2_with_its_output_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let (url, gateway) = gateway(true);
    let config = config(dir.path(), &url, &["echo lint says no; exit 1"]);
    let run = stop(&config, dir.path());
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(run.stderr.contains("lint says no"), "{}", run.stderr);
    let seen = gateway.join().unwrap();
    assert!(seen[0].contains(r#""running":true"#), "{}", seen[0]);
    assert!(seen[1].contains(r#""passed":false"#));
}

#[test]
fn passing_scripts_exit_0() {
    let dir = tempfile::tempdir().unwrap();
    let (url, gateway) = gateway(true);
    let config = config(dir.path(), &url, &["true"]);
    let run = stop(&config, dir.path());
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let seen = gateway.join().unwrap();
    assert!(seen[0].contains(r#""running":true"#));
    assert!(seen[1].contains(r#""passed":true"#));
}

#[test]
fn a_missing_configuration_exits_0_and_blocks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let run = stop(&dir.path().join("missing.json"), dir.path());
    assert_eq!(run.code, Some(0));
}

#[test]
fn the_scripts_run_in_the_directory_of_the_agent_with_both_outputs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("marker"), "x").unwrap();
    let (url, gateway) = gateway(true);
    let config = config(
        dir.path(),
        &url,
        &["test -f marker", "echo out; echo err >&2; exit 3"],
    );
    let run = stop(&config, dir.path());
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr.contains("out") && run.stderr.contains("err"),
        "{}",
        run.stderr
    );
    let request = &gateway.join().unwrap()[1];
    assert!(
        request.starts_with("POST /hooks/before_done HTTP/1.1"),
        "{request}"
    );
    assert!(request.contains("X-Fogon-Run: RUN-1"));
    assert!(request.contains("Authorization: Bearer s3cret"));
}

#[test]
fn an_unreachable_gateway_does_not_hide_a_failing_script() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path(), "http://127.0.0.1:1", &["exit 1"]);
    let run = stop(&config, dir.path());
    assert_eq!(run.code, Some(2), "{}", run.stderr);
}
