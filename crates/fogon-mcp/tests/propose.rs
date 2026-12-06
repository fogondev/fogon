//! `memory_propose` and `memory_proposals` as an agent's provider CLI calls them: JSON-RPC lines
//! over stdio against a real memory repo.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers may panic

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

const MEMORY: &str = "# architect\n\n## Resolve the tree first\nRun cargo tree.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n";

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

fn memory_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Human"]);
    git(dir.path(), &["config", "user.email", "human@example.com"]);
    for (role, text) in [("architect", MEMORY), ("developer", "## Own\nx\n")] {
        let role_dir = dir.path().join("roles").join(role);
        fs::create_dir_all(&role_dir).unwrap();
        fs::write(role_dir.join("MEMORY.md"), text).unwrap();
    }
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "init"]);
    dir
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(role: &str, agent: &str, memory: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"))
            .args(["serve", "--role", role, "--agent", agent, "--memory"])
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
        session.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        session
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "server closed stdout"
            );
            let message: Value = serde_json::from_str(&line).expect("stdout carries only JSON");
            if message["id"] == json!(id) {
                return message;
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

fn valid() -> Value {
    json!({
        "kind": "add",
        "title": "Name the owner of each risk",
        "body": "Every risk in a spec has one owner.",
        "reason": "Two risks had no owner in FOGO-58.",
        "task": "fogon/FOGO-58"
    })
}

fn with(field: &str, value: Value) -> Value {
    let mut input = valid();
    input[field] = value;
    input
}

#[test]
fn a_proposal_is_recorded_with_the_servers_identity_and_listed() {
    let repo = memory_repo();
    let before = git(repo.path(), &["rev-parse", "HEAD"]).trim().to_owned();
    let mut session = Session::start("architect", "arch-1", repo.path());

    let result = session.call("memory_propose", &valid());
    assert_eq!(result["isError"], false, "{result}");
    let summary = &result["structuredContent"]["proposal"];
    let id = summary["id"].as_str().unwrap();
    assert_eq!(summary["kind"], "add");
    assert_eq!(summary["title"], "Name the owner of each risk");
    assert_eq!(summary["target"], Value::Null);
    assert_eq!(summary["agent"], "arch-1");
    assert_eq!(summary["task"], "fogon/FOGO-58");
    assert!(summary["created_at"].as_str().unwrap().ends_with('Z'));
    assert_eq!(
        result["content"][0]["text"],
        format!("Proposal {id} recorded; waiting for the human's approval.")
    );

    let stored = fs::read_to_string(repo.path().join(format!("proposals/{id}.json"))).unwrap();
    assert!(stored.contains("\"role\": \"architect\"") && stored.contains("\"agent\": \"arch-1\""));
    assert_eq!(git(repo.path(), &["status", "--porcelain"]), "");
    assert_eq!(
        git(repo.path(), &["diff", "--name-only", &before, "HEAD"]),
        format!("proposals/{id}.json\n")
    );
    let message = git(repo.path(), &["log", "-1", "--format=%B"]);
    assert!(
        message.starts_with("memory(architect): propose add \"Name the owner of each risk\"\n")
    );
    for trailer in [
        format!("Proposal: {id}"),
        "Proposed-by: arch-1 (architect)".to_owned(),
        "Task: fogon/FOGO-58".to_owned(),
    ] {
        assert!(
            message.lines().any(|l| l == trailer),
            "{trailer} in {message}"
        );
    }

    let listed = session.call("memory_proposals", &json!({}));
    assert_eq!(listed["structuredContent"]["proposals"], json!([summary]));
}

#[test]
fn proposals_of_other_roles_are_not_listed() {
    let repo = memory_repo();
    let mut developer = Session::start("developer", "dev-1", repo.path());
    developer.call("memory_propose", &valid());
    let mut architect = Session::start("architect", "arch-1", repo.path());
    let listed = architect.call("memory_proposals", &json!({}));
    assert_eq!(listed["structuredContent"]["proposals"], json!([]));
    assert_eq!(listed["content"][0]["text"], "No pending proposals.\n");
    let mine = developer.call("memory_proposals", &json!({}));
    assert_eq!(
        mine["structuredContent"]["proposals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let extra = architect.call("memory_proposals", &json!({"role": "developer"}));
    assert_eq!(extra["isError"], true);
}

#[test]
fn refusals_are_tool_errors_that_change_nothing() {
    let repo = memory_repo();
    let (head, status) = (
        git(repo.path(), &["rev-parse", "HEAD"]),
        git(repo.path(), &["status", "--porcelain"]),
    );
    let mut session = Session::start("architect", "arch-1", repo.path());
    let cases = [
        (with("title", json!("ab")), "title"),
        (
            with("title", json!("Resolve the tree first!")),
            "role:architect#resolve-the-tree-first",
        ),
        (with("body", json!("fine\n# heading")), "body"),
        (
            with("body", json!("a <!-- b")),
            "body must not contain HTML comment markers",
        ),
        (
            with("title", json!("a --> b")),
            "title must not contain HTML comment markers",
        ),
        (with("reason", json!("")), "reason"),
        (with("task", json!("not a task")), "task"),
        (
            with("kind", json!("replace")),
            "target is required for replace",
        ),
        (
            with("target", json!("role:architect#x")),
            "target is not allowed for add",
        ),
        (
            json!({"kind": "remove", "target": "role:developer#own", "reason": "r", "task": "fogon/FOGO-1"}),
            "target role:developer#own is not an entry of role architect",
        ),
        (
            json!({"kind": "remove", "target": "role:architect#nope", "reason": "r", "task": "fogon/FOGO-1"}),
            "is not an entry of role architect",
        ),
        (with("role", json!("developer")), "role"),
        (json!({"kind": "add"}), "reason"),
    ];
    for (input, needle) in cases {
        let result = session.call("memory_propose", &input);
        assert_eq!(result["isError"], true, "{input}: {result}");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(needle), "{input}: {text}");
    }
    for hidden in ["\u{E0041}", "\u{202E}", "\u{200B}", "\u{FE0F}", "\u{3164}"] {
        for field in ["title", "body", "reason"] {
            let input = with(field, json!(format!("visible {hidden} text")));
            let result = session.call("memory_propose", &input);
            assert_eq!(result["isError"], true, "{field} {hidden:?}");
            let text = result["content"][0]["text"].as_str().unwrap();
            assert!(
                text.starts_with(&format!("{field} contains hidden character U+")),
                "{text}"
            );
        }
    }
    assert_eq!(git(repo.path(), &["rev-parse", "HEAD"]), head);
    assert_eq!(git(repo.path(), &["status", "--porcelain"]), status);
}

#[test]
fn control_characters_never_reach_the_file() {
    let repo = memory_repo();
    let mut session = Session::start("architect", "arch-1", repo.path());
    let mut input = valid();
    input["title"] = json!("Clean\u{1b}[31m title\u{7}");
    input["body"] = json!("line one\r\nline\u{0} two");
    input["reason"] = json!("because\r");
    let result = session.call("memory_propose", &input);
    let id = result["structuredContent"]["proposal"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let stored = fs::read_to_string(repo.path().join(format!("proposals/{id}.json"))).unwrap();
    assert!(
        stored.chars().all(|c| !c.is_control() || c == '\n'),
        "{stored:?}"
    );
    let json: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(json["title"], "Clean[31m title");
    assert_eq!(json["body"], "line one\nline two");
}

#[test]
fn four_server_processes_write_twenty_proposals_without_losing_one() {
    let repo = memory_repo();
    let before: usize = git(repo.path(), &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap();
    let path = repo.path().to_owned();
    let writers: Vec<_> = (0..4)
        .map(|writer| {
            let path = path.clone();
            std::thread::spawn(move || {
                let mut session = Session::start("architect", &format!("arch-{writer}"), &path);
                for n in 0..5 {
                    let input = with("title", json!(format!("Lesson {writer} number {n}")));
                    let result = session.call("memory_propose", &input);
                    assert_eq!(result["isError"], false, "{result}");
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    assert_eq!(
        fs::read_dir(repo.path().join("proposals")).unwrap().count(),
        20
    );
    let after: usize = git(repo.path(), &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap();
    assert_eq!(after - before, 20);
    git(repo.path(), &["fsck", "--strict"]);
    assert_eq!(git(repo.path(), &["status", "--porcelain"]), "");
    let mut session = Session::start("architect", "arch-9", repo.path());
    let listed = session.call("memory_proposals", &json!({}));
    assert_eq!(
        listed["structuredContent"]["proposals"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    let twenty_first = session.call("memory_propose", &valid());
    assert_eq!(twenty_first["isError"], true);
    assert_eq!(
        twenty_first["content"][0]["text"],
        "20 proposals are waiting for the human; try again after they are decided"
    );
}
