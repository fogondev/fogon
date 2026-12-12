//! `fogon-mcp serve` as an agent runs it: MCP over stdio, every tool relayed to the gateway of the
//! runtime named in the environment, with the secret of the run.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// A gateway that records each request and answers what it is told to.
struct FakeGateway {
    port: u16,
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
}

/// Answers every request with `status` and `body`; records (request line + headers, body).
fn gateway(status: u16, body: &'static str) -> FakeGateway {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0_usize;
            let mut first = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                if first.is_empty() {
                    line.trim().clone_into(&mut first);
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            let mut payload = vec![0; length];
            reader.read_exact(&mut payload).unwrap();
            log.lock()
                .unwrap()
                .push((first, head, String::from_utf8(payload).unwrap()));
            let mut out = stream;
            let answer = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = out.write_all(answer.as_bytes());
        }
    });
    FakeGateway { port, seen }
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    hello: Value,
}

fn command(port: u16, talk: bool) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
    command
        .arg("serve")
        .env_clear()
        .env("FOGON_GATEWAY_URL", format!("http://127.0.0.1:{port}"))
        .env("FOGON_RUN_SECRET", "s3cret-of-the-run")
        .env("FOGON_RUN_ID", "run-1");
    if talk {
        command.env("FOGON_TALK", "1");
    }
    command
}

impl Session {
    fn start(port: u16) -> Self {
        Self::start_as(port, false)
    }

    fn start_as(port: u16, talk: bool) -> Self {
        let mut child = command(port, talk)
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
            hello: Value::Null,
        };
        session.hello = session.initialize();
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

    fn initialize(&mut self) -> Value {
        let reply = self.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"}
            }),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        reply
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        let reply = self.request("tools/call", &json!({"name": tool, "arguments": arguments}));
        reply["result"].clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

#[test]
fn it_offers_the_work_tools_and_the_memory_tools() {
    let fake = gateway(200, r#"{"content":"x","is_error":false}"#);
    let mut session = Session::start(fake.port);
    assert_eq!(session.hello["result"]["serverInfo"]["name"], "fogon");
    let instructions = session.hello["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("deliver_result"), "{instructions}");
    assert!(instructions.contains("create_ticket"), "{instructions}");
    let tools = session.request("tools/list", &json!({}));
    let mut names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "consolidate",
            "context_pack",
            "create_ticket",
            "deliver_result",
            "get_ticket",
            "link_pr",
            "outcomes",
            "recall",
            "reflect",
            "remember",
            "report_problem",
        ]
    );
}

#[test]
fn a_conversation_turn_lists_only_the_read_tools_and_relays_nothing_else() {
    let fake = gateway(200, r#"{"content":"x","is_error":false}"#);
    let mut session = Session::start_as(fake.port, true);
    let instructions = session.hello["result"]["instructions"].as_str().unwrap();
    assert!(!instructions.contains("deliver_result"), "{instructions}");
    let tools = session.request("tools/list", &json!({}));
    let mut names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["context_pack", "propose_ticket", "recall"]);
    for write in [
        "remember",
        "reflect",
        "consolidate",
        "deliver_result",
        "link_pr",
        "report_problem",
        "get_ticket",
        "create_ticket",
    ] {
        let result = session.call(write, &json!({"summary": "x", "outcome": "done"}));
        assert_eq!(result["isError"], json!(true), "{write}");
    }
    assert!(
        fake.seen.lock().unwrap().is_empty(),
        "no write tool reached the gateway"
    );
}

#[test]
fn a_call_goes_to_the_gateway_with_the_run_the_secret_and_the_arguments() {
    let fake = gateway(
        200,
        r#"{"content":"{\"key\":\"FOGO-1\"}","is_error":false}"#,
    );
    let mut session = Session::start(fake.port);
    let result = session.call("get_ticket", &json!({}));
    assert_eq!(text(&result), r#"{"key":"FOGO-1"}"#);
    assert_ne!(result["isError"], json!(true));
    session.call(
        "deliver_result",
        &json!({"outcome": "done", "summary": "ok"}),
    );
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].0, "POST /tools/get_ticket HTTP/1.1");
    assert!(seen[0].1.contains("X-Fogon-Run: run-1"), "{}", seen[0].1);
    assert!(
        seen[0]
            .1
            .contains("Authorization: Bearer s3cret-of-the-run"),
        "{}",
        seen[0].1
    );
    assert_eq!(seen[1].0, "POST /tools/deliver_result HTTP/1.1");
    let body: Value = serde_json::from_str(&seen[1].2).unwrap();
    assert_eq!(body, json!({"outcome": "done", "summary": "ok"}));
}

#[test]
fn a_tool_error_of_the_orchestrator_is_a_tool_error_for_the_agent() {
    let fake = gateway(
        200,
        r#"{"content":"outcome must be done, review or blocked","is_error":true}"#,
    );
    let mut session = Session::start(fake.port);
    let result = session.call("deliver_result", &json!({"outcome": "x", "summary": "y"}));
    assert_eq!(result["isError"], json!(true));
    assert!(text(&result).contains("outcome must be"));
}

#[test]
fn a_refused_secret_says_so_without_showing_it() {
    let fake = gateway(401, r#"{"error":"unknown run or secret"}"#);
    let mut session = Session::start(fake.port);
    let result = session.call("get_ticket", &json!({}));
    assert_eq!(result["isError"], json!(true));
    let message = text(&result);
    assert!(message.contains("no longer valid"), "{message}");
    assert!(!message.contains("s3cret-of-the-run"));
}

#[test]
fn a_tool_the_server_does_not_list_goes_nowhere() {
    let fake = gateway(200, r#"{"content":"x","is_error":false}"#);
    let mut session = Session::start(fake.port);
    let result = session.call("rm_everything", &json!({}));
    assert_eq!(result["isError"], json!(true));
    assert!(fake.seen.lock().unwrap().is_empty());
}

#[test]
fn an_unreachable_gateway_is_a_tool_error_not_a_crash() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let mut session = Session::start(port);
    let result = session.call("get_ticket", &json!({}));
    assert_eq!(result["isError"], json!(true));
    assert!(text(&result).contains("cannot be reached"));
}

#[test]
fn without_the_run_environment_it_refuses_to_start_and_names_the_variable() {
    for missing in ["FOGON_GATEWAY_URL", "FOGON_RUN_SECRET", "FOGON_RUN_ID"] {
        let mut cmd = command(1, false);
        cmd.env_remove(missing);
        let output = cmd.stdin(Stdio::null()).output().unwrap();
        assert!(!output.status.success(), "{missing}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(missing), "{stderr}");
        assert!(output.stdout.is_empty(), "nothing on stdout");
    }
}

#[test]
fn an_unrelated_secret_in_the_environment_never_reaches_stdout() {
    let fake = gateway(200, r#"{"content":"x","is_error":false}"#);
    let mut cmd = command(fake.port, false);
    cmd.env("UNRELATED_TOKEN", "tok_leak");
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&output.stdout).contains("tok_leak"));
}

#[test]
fn the_memory_tools_offer_a_scope_and_the_call_relays_it_untouched() {
    let fake = gateway(200, r#"{"content":"proposed","is_error":false}"#);
    let mut session = Session::start(fake.port);
    let tools = session.request("tools/list", &json!({}));
    let remember = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "remember")
        .unwrap()
        .clone();
    let scope = &remember["inputSchema"]["properties"]["scope"];
    assert_eq!(scope["default"], "project", "{scope}");
    assert!(
        remember["inputSchema"].to_string().contains("\"agent\""),
        "{remember}"
    );
    // The agent names a scope, never a space: the gateway fixes the space of the run.
    session.call(
        "remember",
        &json!({"task": "FOGO-1", "text": "a note for later", "scope": "agent"}),
    );
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen[0].0, "POST /tools/remember HTTP/1.1");
    let sent: Value = serde_json::from_str(&seen[0].2).unwrap();
    assert_eq!(sent["scope"], "agent");
    assert!(sent.get("space").is_none(), "{sent}");
}
