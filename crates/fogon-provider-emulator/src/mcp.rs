//! The emulated agent's side of MCP: starts the server a `--mcp-config` names, lists its tools
//! and calls the scripted ones over stdio (one JSON-RPC message per line). Blocking and
//! bounded: a server that does not answer in [`ANSWER_TIMEOUT`] ends the exchange.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::McpCall;

/// How long one answer of the server may take.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// The server entry of the config: its command, arguments and `env`. The value of `--mcp-config`
/// is inline JSON or the path of a file.
type Server = (String, Vec<String>, Vec<(String, String)>);

fn server_of(args: &[String]) -> Result<Server, String> {
    let at = args
        .iter()
        .position(|a| a == "--mcp-config")
        .ok_or("no --mcp-config")?;
    let raw = args.get(at + 1).ok_or("--mcp-config has no value")?;
    let text = if raw.trim_start().starts_with('{') {
        raw.clone()
    } else {
        std::fs::read_to_string(raw).map_err(|e| format!("cannot read the config: {}", e.kind()))?
    };
    let config: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let server = config
        .get("mcpServers")
        .and_then(Value::as_object)
        .and_then(|servers| servers.values().next())
        .ok_or("no server in the config")?;
    let command = server
        .get("command")
        .and_then(Value::as_str)
        .ok_or("the server has no command")?
        .to_owned();
    let args = server
        .get("args")
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        });
    // As the real provider does: the server's `env` is the server's own, never the agent's.
    let env = server
        .get("env")
        .and_then(Value::as_object)
        .map_or_default(|vars| {
            vars.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
                .collect()
        });
    Ok((command, args, env))
}

struct Session {
    stdin: std::process::ChildStdin,
    rx: mpsc::Receiver<String>,
}

impl Session {
    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())
    }

    fn ask(&mut self, id: u64, method: &str, params: &Value) -> Result<Value, String> {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let line = self
                .rx
                .recv_timeout(ANSWER_TIMEOUT)
                .map_err(|_| format!("{method}: no answer"))?;
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value.get("id") == Some(&json!(id)) {
                return Ok(value);
            }
        }
    }
}

/// Makes the scripted calls and returns one log line per exchange. The log never holds an
/// environment value.
pub(crate) fn call(args: &[String], calls: &[McpCall]) -> Vec<Value> {
    match exchange(args, calls) {
        Ok(lines) => lines,
        Err(reason) => vec![json!({"mcp_error": reason})],
    }
}

fn exchange(args: &[String], calls: &[McpCall]) -> Result<Vec<Value>, String> {
    let (command, server_args, server_env) = server_of(args)?;
    let mut child = Command::new(&command)
        .args(&server_args)
        .envs(server_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start the server: {}", e.kind()))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let mut session = Session { stdin, rx };
    let mut lines = Vec::new();
    let outcome = (|| -> Result<(), String> {
        session.ask(
            1,
            "initialize",
            &json!({"protocolVersion": "2024-11-05", "capabilities": {},
                   "clientInfo": {"name": "fogon-provider-emulator", "version": "0"}}),
        )?;
        session.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        let listed = session.ask(2, "tools/list", &json!({}))?;
        let names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .map_or_default(|tools| tools.iter().filter_map(|t| t["name"].as_str()).collect());
        lines.push(json!({"mcp_tools": names}));
        for (i, scripted) in calls.iter().enumerate() {
            let answer = session.ask(
                10 + i as u64,
                "tools/call",
                &json!({"name": scripted.tool, "arguments": scripted.arguments}),
            )?;
            let text: String = answer["result"]["content"]
                .as_array()
                .map_or_default(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect());
            lines.push(json!({
                "mcp_call": scripted.tool,
                "is_error": answer["result"]["isError"].as_bool().unwrap_or(answer.get("error").is_some()),
                "text": text,
            }));
        }
        Ok(())
    })();
    drop(session);
    let _ = child.kill();
    let _ = child.wait();
    if let Err(reason) = outcome {
        lines.push(json!({"mcp_error": reason}));
    }
    Ok(lines)
}
