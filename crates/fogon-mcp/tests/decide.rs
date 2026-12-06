//! The whole loop as a user lives it: an agent proposes through `fogon-mcp`, the human approves
//! with `fogon memory`, and the next recall returns the entry.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers may panic

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The `fogon` binary, built next to `fogon-mcp` (built here when only this package was built).
fn fogon_binary() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_fogon-mcp")).with_file_name("fogon");
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "-p", "fogon-cli", "--bin", "fogon"])
            .status()
            .unwrap();
        assert!(status.success(), "fogon-cli builds");
    }
    path
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(memory: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"))
            .args([
                "serve",
                "--role",
                "architect",
                "--agent",
                "arch-1",
                "--memory",
            ])
            .arg(memory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the server starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        session.request(
            "initialize",
            &json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        writeln!(
            session.stdin,
            r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
        )
        .unwrap();
        session
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "server closed stdout"
            );
            let reply: Value = serde_json::from_str(&line).expect("stdout carries only JSON");
            if reply["id"] == json!(id) {
                return reply;
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        self.request("tools/call", &json!({"name": tool, "arguments": arguments}))["result"].clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn propose_through_mcp_approve_with_fogon_recall_through_mcp() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Human"]);
    git(root, &["config", "user.email", "human@example.com"]);
    fs::create_dir_all(root.join("roles/architect")).unwrap();
    fs::write(root.join("roles/architect/MEMORY.md"), "# architect\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "init"]);
    let mut session = Session::start(root);

    let proposed = session.call(
        "memory_propose",
        &json!({"kind": "add", "title": "Name the owner of each risk", "body": "Every risk has one owner.",
                "reason": "Two risks had no owner.", "task": "fogon/FOGO-58"}),
    );
    assert_eq!(proposed["isError"], false, "{proposed}");
    let id = proposed["structuredContent"]["proposal"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = session.call("memory_recall", &json!({"scopes": ["role"]}));
    assert_eq!(
        before["structuredContent"]["hits"],
        json!([]),
        "pending is not memory yet"
    );

    let approve = Command::new(fogon_binary())
        .args(["memory", "approve", &id, "--memory"])
        .arg(root)
        .output()
        .unwrap();
    assert!(
        approve.status.success(),
        "{}",
        String::from_utf8_lossy(&approve.stderr)
    );

    let after = session.call("memory_recall", &json!({"scopes": ["role"]}));
    let hits = after["structuredContent"]["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{after}");
    assert_eq!(hits[0]["title"], "Name the owner of each risk");
    assert_eq!(hits[0]["source"]["agent"], "arch-1");
    assert_eq!(hits[0]["source"]["task"], "fogon/FOGO-58");
    let pending = session.call("memory_proposals", &json!({}));
    assert_eq!(pending["structuredContent"]["proposals"], json!([]));
}
