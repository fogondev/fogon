//! The `fogon-multica-emulator` binary as a person runs it: its output, its exit codes and what it
//! writes to stderr.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::io::{BufRead, BufReader, Read};
use std::net::{SocketAddr, TcpListener};
use std::process::{Child, Command, Stdio};

use serde_json::json;
use support::{TOKEN, call, exchange, get, request, seed_path};

/// A running binary; killed when dropped.
struct Running {
    child: Child,
    addr: SocketAddr,
    first_line: String,
}

impl Running {
    fn start(seed: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fogon-multica-emulator"))
            .arg("--seed")
            .arg(seed)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary starts");
        let mut first_line = String::new();
        BufReader::new(child.stdout.as_mut().unwrap())
            .read_line(&mut first_line)
            .unwrap();
        let url = first_line
            .trim()
            .strip_prefix("listening on http://")
            .expect("the first line")
            .to_owned();
        Self {
            child,
            addr: url.parse().expect("an address"),
            first_line: first_line.trim().to_owned(),
        }
    }

    /// Stops it and returns everything it wrote to stderr.
    fn stderr(mut self) -> String {
        self.child.kill().unwrap();
        let mut text = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        let _ = self.child.wait();
        text
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
fn ac1_the_first_stdout_line_is_the_url_and_the_port_answers() {
    let running = Running::start(&seed_path());
    assert!(
        running
            .first_line
            .starts_with("listening on http://127.0.0.1:"),
        "{}",
        running.first_line
    );
    assert!(running.addr.ip().is_loopback());
    let config = exchange(running.addr, &request("GET", "/api/config", &[], "")).unwrap();
    assert_eq!(config.body, json!({"server_version": "0.11.1"}));
}

#[test]
fn ac2_the_binary_has_no_option_to_change_the_address() {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon-multica-emulator"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--seed") && help.contains("--port"), "{help}");
    for option in ["--host", "--bind", "--address", "--listen"] {
        assert!(!help.contains(option), "{help}");
    }
    assert!(
        help.contains("handmade-brigade.json") && help.contains("multica-emulator.yaml"),
        "{help}"
    );
}

#[test]
fn ac3_an_invalid_seed_exits_2_with_one_line_per_problem_and_never_prints_the_token() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed.json");
    let seed = json!({
        "token": "my secret token",
        "workspace": {"id": "00000000-0000-4000-8000-000000000001", "slug": "w"},
        "statuses": [{"key": "done"}, {"key": "cancelled"}],
        "runtimes": [{"id": "00000000-0000-4000-8000-0000000000a1", "name": "r", "provider": "p", "runtime_mode": "local", "status": "online"}],
        "agents": [
            {"id": "not-a-uuid", "name": "a", "runtime_id": "00000000-0000-4000-8000-0000000000a1"},
            {"id": "00000000-0000-4000-8000-0000000000a1", "name": "b", "runtime_id": "00000000-0000-4000-8000-0000000000b2"}
        ]
    });
    std::fs::write(&path, seed.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon-multica-emulator"))
        .arg("--seed")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty(), "nothing on stdout");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    for want in [
        "seed: token: must be 1 to 256 visible ASCII characters",
        "seed: statuses: missing the todo status",
        "seed: agents[0].id: not a UUID",
        "seed: agents[1].id: duplicate ID",
        "seed: agents[1].runtime_id: not a seeded runtime",
    ] {
        assert!(lines.contains(&want), "{want} in {lines:?}");
    }
    assert_eq!(lines.len(), 5);
    assert!(
        !stderr.contains("my secret token") && !stderr.contains("secret"),
        "{stderr}"
    );
}

#[test]
fn a_missing_seed_file_exits_2_and_a_busy_port_exits_1() {
    let missing = Command::new(env!("CARGO_BIN_EXE_fogon-multica-emulator"))
        .args(["--seed", "/nonexistent/seed.json"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr).trim(),
        "seed: cannot read the file"
    );

    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let busy = Command::new(env!("CARGO_BIN_EXE_fogon-multica-emulator"))
        .arg("--seed")
        .arg(seed_path())
        .args(["--port", &port])
        .output()
        .unwrap();
    assert_eq!(busy.status.code(), Some(1));
    assert_eq!(busy.stdout, Vec::<u8>::new());
    assert_eq!(String::from_utf8_lossy(&busy.stderr).lines().count(), 1);
}

#[test]
fn ac6_every_refusal_prints_one_stderr_line() {
    let running = Running::start(&seed_path());
    let addr = running.addr;
    assert_eq!(call(addr, "GET", "/api/issues", "").status, 501);
    assert_eq!(
        call(
            addr,
            "DELETE",
            "/api/projects/00000000-0000-4000-8000-00000000001e",
            ""
        )
        .status,
        501
    );
    let no_token = request("GET", "/api/agents", &["X-Workspace-Slug: fogondev"], "");
    assert_eq!(exchange(addr, &no_token).unwrap().status, 401);
    assert_eq!(get(addr, "/api/agents").status, 200);
    let stderr = running.stderr();
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines,
        [
            "emulator: 501 GET /api/issues: not in the contract: GET /api/issues",
            "emulator: 501 DELETE /api/projects/00000000-0000-4000-8000-00000000001e: not in the contract: DELETE /api/projects/00000000-0000-4000-8000-00000000001e",
            "emulator: 401 GET /api/agents: unauthorized",
        ]
    );
    assert!(!stderr.contains(TOKEN));
}

#[test]
fn ac14a_a_path_cannot_forge_a_line_or_a_terminal_sequence() {
    let running = Running::start(&seed_path());
    let addr = running.addr;
    // A raw line feed in the request line, an ESC byte and a non-ASCII byte.
    for path in [
        &b"/a\nforged: line"[..],
        b"/esc\x1b[31mred",
        "/cl\u{e9}".as_bytes(),
        b"/back\\slash",
    ] {
        let mut raw = b"GET ".to_vec();
        raw.extend_from_slice(path);
        raw.extend_from_slice(b" HTTP/1.1\r\nConnection: close\r\n\r\n");
        assert_eq!(exchange(addr, &raw).unwrap().status, 501);
    }
    let log = get(addr, "/_emulator/log").body;
    let stderr = running.stderr();
    let expected = [
        "/a\\x0aforged: line",
        "/esc\\x1b[31mred",
        "/cl\\xc3\\xa9",
        "/back\\x5cslash",
    ];
    assert_eq!(stderr.lines().count(), 4, "{stderr:?}");
    assert!(
        stderr
            .bytes()
            .all(|b| b == b'\n' || (0x20..=0x7e).contains(&b)),
        "{stderr:?}"
    );
    for (index, path) in expected.iter().enumerate() {
        assert!(
            stderr
                .lines()
                .nth(index)
                .unwrap()
                .starts_with(&format!("emulator: 501 GET {path}: ")),
            "{stderr:?}"
        );
        assert_eq!(log["requests"][index]["path"], *path);
        assert!(
            log["unexpected"][index]
                .as_str()
                .unwrap()
                .starts_with(&format!("501 GET {path}: "))
        );
    }
}
