//! The emulator on a Unix socket (FOGO-140): the same answers as over TCP, and the flag's refusals.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

use fogon_multica_emulator::Emulator;
use support::{Answer, TOKEN, WORKSPACE, read_answer, request, seed, seed_path};

fn over_socket(path: &Path, method: &str, uri: &str, body: &str) -> Answer {
    let auth = format!("Authorization: Bearer {TOKEN}");
    let slug = format!("X-Workspace-Slug: {WORKSPACE}");
    let mut stream = UnixStream::connect(path).expect("connect");
    let _ = stream.write_all(&request(method, uri, &[&auth, &slug], body));
    read_answer(&mut stream).expect("an answer")
}

#[test]
fn the_same_requests_get_the_same_answers_over_tcp_and_over_a_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.sock");
    let tcp = Emulator::start(seed()).unwrap();
    let unix = Emulator::start_unix(seed(), &path).unwrap();
    assert_eq!(unix.socket_path(), Some(path.as_path()));
    assert_eq!(unix.url(), "http://localhost");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    for (method, uri) in [
        ("GET", "/api/config"),
        ("GET", "/api/agents"),
        ("GET", "/_emulator/state"),
        ("GET", "/no/such/path"),
    ] {
        let over_tcp = support::call(tcp.local_addr(), method, uri, "");
        let over_unix = over_socket(&path, method, uri, "");
        assert_eq!(over_tcp.status, over_unix.status, "{uri}");
        assert_eq!(over_tcp.body, over_unix.body, "{uri}");
    }
}

#[test]
fn dropping_a_socket_emulator_removes_the_socket_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.sock");
    drop(Emulator::start_unix(seed(), &path).unwrap());
    assert!(!path.exists());
}

#[test]
fn invalid_socket_paths_are_refused_and_nothing_is_bound() {
    let dir = tempfile::tempdir().unwrap();
    let taken = dir.path().join("taken");
    std::fs::write(&taken, "x").unwrap();
    let long = dir.path().join("x".repeat(120));
    for bad in [
        Path::new("relative.sock").to_path_buf(),
        long,
        taken.clone(),
        dir.path().join("missing/m.sock"),
    ] {
        let error = Emulator::start_unix(seed(), &bad).err().expect("refused");
        assert!(error.contains("socket"), "{error}");
        assert!(!bad.exists() || bad == taken, "{bad:?}");
    }
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "x", "left alone");
}

fn binary(args: &[&str]) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_fogon-multica-emulator"))
        .arg("--seed")
        .arg(seed_path())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts")
}

#[test]
fn the_binary_prints_the_unix_line_and_answers_on_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.sock");
    let mut child = binary(&["--socket", path.to_str().unwrap()]);
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), format!("listening on unix:{}", path.display()));
    let config = over_socket(&path, "GET", "/api/config", "");
    assert_eq!(config.status, 200);
    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn the_binary_refuses_each_invalid_socket_case_with_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let taken = dir.path().join("taken");
    std::fs::write(&taken, "x").unwrap();
    let missing = dir.path().join("missing/m.sock");
    let ok = dir.path().join("ok.sock");
    let cases: Vec<Vec<&str>> = vec![
        vec!["--socket", "relative.sock"],
        vec!["--socket", taken.to_str().unwrap()],
        vec!["--socket", missing.to_str().unwrap()],
        vec!["--socket", ok.to_str().unwrap(), "--port", "0"],
    ];
    for args in cases {
        let output = binary(&args).wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!ok.exists(), "{args:?}");
    }
}
