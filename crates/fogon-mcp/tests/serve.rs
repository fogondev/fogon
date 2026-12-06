//! `fogon-mcp serve` as an agent's provider CLI drives it: JSON-RPC lines over stdio.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers may panic

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

const ARCHITECT: &str = "# architect — learned memory\n\n\
<!-- Entry format:\n## <short rule or lesson>\n<one to three lines>\nSource: <agent name>, <project>/<issue key>, <YYYY-MM-DD>\n-->\n\n\
## Resolve the dependency tree first\nRun cargo tree before proposing options.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n\n\
## Keep specs short\nReaders skim; the dependency of every section must be clear.\nSource: Architect, fogon/FOGO-16, 2026-12-02\n\n\
## Plan the migración\nTake a backup first.\nSource: Architect, fogon/FOGO-17, 2026-12-03\n";

fn memory_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["init", "-q"])
        .status()
        .unwrap();
    assert!(status.success());
    for (role, text) in [
        ("architect", ARCHITECT),
        ("developer", "## Own rule\nonly the developer\n"),
    ] {
        let role_dir = dir.path().join("roles").join(role);
        fs::create_dir_all(&role_dir).unwrap();
        fs::write(role_dir.join("MEMORY.md"), text).unwrap();
    }
    dir
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(role: &str, memory: &Path) -> Self {
        Self::start_in(role, memory, None)
    }

    fn start_in(role: &str, memory: &Path, project_dir: Option<&Path>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
        command
            .args(["serve", "--role", role, "--agent", "arch-1", "--memory"])
            .arg(memory);
        if let Some(dir) = project_dir {
            command.arg("--project-dir").arg(dir);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the server starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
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

    fn recall(&mut self, arguments: &Value) -> Value {
        let reply = self.request(
            "tools/call",
            &json!({"name": "memory_recall", "arguments": arguments}),
        );
        reply["result"].clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn titles(result: &Value) -> Vec<String> {
    result["structuredContent"]["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn initialize_names_the_server_and_offers_tools_only() {
    let repo = memory_repo();
    let mut session = Session::start("architect", repo.path());
    let reply = session.initialize();
    let result = &reply["result"];
    assert_eq!(result["serverInfo"]["name"], "fogon-memory");
    let capabilities = result["capabilities"].as_object().unwrap();
    assert!(capabilities.contains_key("tools"));
    assert_eq!(capabilities.len(), 1, "tools only: {capabilities:?}");
}

/// The parts of a JSON Schema the contract fixes (spec AC 24): names, required, types, enums,
/// patterns and limits.
fn shape(schema: &Value) -> Value {
    let Some(object) = schema.as_object() else {
        return schema.clone();
    };
    let mut out = serde_json::Map::new();
    for (key, value) in object {
        match key.as_str() {
            "type" => {
                let kept: Vec<Value> = match value {
                    Value::Array(types) => types.iter().filter(|t| *t != "null").cloned().collect(),
                    one => vec![one.clone()],
                };
                out.insert(key.clone(), kept.first().cloned().unwrap_or(Value::Null));
            }
            "enum"
            | "minLength"
            | "maxLength"
            | "minimum"
            | "maximum"
            | "minItems"
            | "maxItems"
            | "uniqueItems"
            | "pattern"
            | "default"
            | "additionalProperties" => {
                out.insert(key.clone(), value.clone());
            }
            "required" if value.as_array().is_some_and(|r| !r.is_empty()) => {
                out.insert(key.clone(), value.clone());
            }
            "items" => {
                out.insert(key.clone(), shape(value));
            }
            "properties" => {
                let props = value
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(name, prop)| (name.clone(), shape(prop)))
                    .collect();
                out.insert(key.clone(), Value::Object(props));
            }
            _ => {}
        }
    }
    Value::Object(out)
}

/// Replace `{"oneOf": [{"const": a}, ...]}` and `$ref` enums by a plain `enum`, so the schema
/// the macro derives and the hand-written contract compare equal.
fn inline(schema: &Value, root: &Value) -> Value {
    match schema {
        Value::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                let target = reference.trim_start_matches('#').trim_start_matches('/');
                let mut found = root;
                for part in target.split('/') {
                    found = &found[part];
                }
                return inline(found, root);
            }
            let mut out: serde_json::Map<String, Value> = object
                .iter()
                .map(|(k, v)| (k.clone(), inline(v, root)))
                .collect();
            if let Some(Value::Array(options)) = out.remove("oneOf") {
                let consts: Vec<Value> = options
                    .iter()
                    .filter_map(|o| o.get("const").cloned())
                    .collect();
                if consts.len() == options.len() {
                    out.insert("enum".into(), Value::Array(consts));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| inline(v, root)).collect()),
        other => other.clone(),
    }
}

#[test]
fn tools_list_matches_the_contract_for_the_tools_that_exist() {
    let contract_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.fogon/contracts/fogon-memory-mcp.yaml");
    let contract: Value =
        serde_saphyr::from_str(&fs::read_to_string(contract_path).unwrap()).unwrap();
    let repo = memory_repo();
    let mut session = Session::start("architect", repo.path());
    session.initialize();
    let listed = session.request("tools/list", &json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();

    let contract_tools = contract["tools"].as_array().unwrap();
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let expected = contract_tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not in the contract"));
        let actual_schema = shape(&inline(&tool["inputSchema"], &tool["inputSchema"]));
        let expected_schema = shape(&inline(&expected["input_schema"], &contract));
        assert_eq!(actual_schema, expected_schema, "input schema of {name}");
    }
    // The contract has three tools; the server exposes the ones that exist so far.
    let mut names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["memory_proposals", "memory_propose", "memory_recall"]
    );
}

#[test]
fn recall_without_query_lists_the_role_entries_in_file_order() {
    let repo = memory_repo();
    let mut session = Session::start("architect", repo.path());
    session.initialize();
    let result = session.recall(&json!({"scopes": ["role"]}));
    assert_eq!(result["isError"], false);
    assert_eq!(
        titles(&result),
        [
            "Resolve the dependency tree first",
            "Keep specs short",
            "Plan the migración"
        ]
    );
    let first = &result["structuredContent"]["hits"][0];
    assert_eq!(
        first["ref"],
        "role:architect#resolve-the-dependency-tree-first"
    );
    assert_eq!(first["scope"], "role");
    assert_eq!(first["text"], "Run cargo tree before proposing options.");
    assert_eq!(
        first["source"],
        json!({"agent": "Architect", "task": "fogon/FOGO-15", "date": "2026-12-01"})
    );
    assert_eq!(
        result["structuredContent"]["notes"],
        json!([]),
        "the template is not an entry"
    );
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("## Resolve the dependency tree first"),
        "{text}"
    );
}

#[test]
fn recall_with_a_query_ranks_and_folds_diacritics() {
    let repo = memory_repo();
    let mut session = Session::start("architect", repo.path());
    session.initialize();
    let ranked = session.recall(&json!({"query": "dependency tree", "scopes": ["role"]}));
    assert_eq!(
        titles(&ranked),
        ["Resolve the dependency tree first", "Keep specs short"]
    );
    let folded = session.recall(&json!({"query": "migracion", "scopes": ["role"]}));
    assert_eq!(titles(&folded), ["Plan the migración"]);
    let syntax = session.recall(&json!({"query": "\"a\" OR b* NEAR( '; DROP TABLE x; --"}));
    assert_eq!(syntax["isError"], false);
}

#[test]
fn a_server_never_returns_another_roles_entries() {
    let repo = memory_repo();
    let mut session = Session::start("developer", repo.path());
    session.initialize();
    for arguments in [
        json!({}),
        json!({"query": "dependency"}),
        json!({"query": "Own rule"}),
    ] {
        let result = session.recall(&arguments);
        assert!(titles(&result).iter().all(|t| t == "Own rule"), "{result}");
    }
}

#[test]
fn a_project_dir_without_fogon_says_project_memory_is_not_available() {
    let repo = memory_repo();
    let empty = tempfile::tempdir().unwrap();
    let mut session = Session::start_in("architect", repo.path(), Some(empty.path()));
    session.initialize();
    let result = session.recall(&json!({"scopes": ["project"]}));
    assert_eq!(titles(&result), Vec::<String>::new());
    assert_eq!(
        result["structuredContent"]["notes"],
        json!(["project memory not available"])
    );
}

#[test]
fn recall_returns_a_project_hit_from_the_checkout() {
    let repo = memory_repo();
    let checkout = tempfile::tempdir().unwrap();
    let specs = checkout.path().join(".fogon/specs");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(
        specs.join("X-1.md"),
        "# X-1\n\n## Data model\nThe zebra table has stripes.\n",
    )
    .unwrap();
    let mut session = Session::start_in("architect", repo.path(), Some(checkout.path()));
    session.initialize();
    let result = session.recall(&json!({"query": "zebra"}));
    let hits = &result["structuredContent"]["hits"];
    assert_eq!(hits[0]["ref"], "project:.fogon/specs/X-1.md#data-model");
    assert_eq!(hits[0]["scope"], "project");
    assert_eq!(hits.as_array().unwrap().len(), 1);
}

#[test]
fn invalid_input_is_a_tool_error_the_agent_can_read() {
    let repo = memory_repo();
    let mut session = Session::start("architect", repo.path());
    session.initialize();
    for arguments in [
        json!({"limit": 51}),
        json!({"limit": 0}),
        json!({"query": "x".repeat(501)}),
        json!({"query": ""}),
        json!({"scopes": ["episodic"]}),
        json!({"scopes": []}),
        json!({"scopes": ["role", "role"]}),
        json!({"role": "developer"}),
    ] {
        let result = session.recall(&arguments);
        assert_eq!(result["isError"], true, "{arguments}: {result}");
        assert!(
            result["content"][0]["text"]
                .as_str()
                .is_some_and(|t| !t.is_empty())
        );
    }
    let unknown = session.request(
        "tools/call",
        &json!({"name": "memory_forget", "arguments": {}}),
    );
    assert!(
        unknown["error"].is_object(),
        "an unknown tool is a protocol error: {unknown}"
    );
}

#[test]
fn bad_flags_exit_2_with_one_stderr_line_and_nothing_on_stdout() {
    let repo = memory_repo();
    let plain = tempfile::tempdir().unwrap();
    let cases: [(&str, &str, &Path); 4] = [
        ("Bad Role", "a", repo.path()),
        ("tester", "a", repo.path()),
        ("architect", "Bad Agent", repo.path()),
        ("architect", "a", plain.path()),
    ];
    for (role, agent, memory) in cases {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"))
            .args(["serve", "--role", role, "--agent", agent, "--memory"])
            .arg(memory)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{role} {agent}");
        assert_eq!(output.stdout, b"");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn the_process_opens_no_socket() {
    let repo = memory_repo();
    let mut session = Session::start("architect", repo.path());
    session.initialize();
    let fds = fs::read_dir(format!("/proc/{}/fd", session.child.id())).unwrap();
    for fd in fds {
        let target = fs::read_link(fd.unwrap().path()).unwrap();
        assert!(
            !target.to_string_lossy().starts_with("socket:"),
            "{target:?}"
        );
    }
}
