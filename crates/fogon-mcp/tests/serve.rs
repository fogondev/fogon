//! `fogon-mcp serve` speaks Brasa's memory tools over stdio for one project and one agent (step 2e; memory is per
//! project since harness v2, S2).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use brasa_core::Brasa;
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::domain::{PORTABLE_VERSION, Policy, PortableEntry, ProfileId, SpaceId, Tier};
use brasa_sqlite::SqliteStore;
use fogon_brasa::PROJECT_PROFILE;
use serde_json::{Value, json};

/// A database holding one rule for the project `fogon` and one for the project `other`, imported
/// by a person.
fn seeded() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("memory.db");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = SqliteStore::open(&db).await.unwrap();
        let brasa = Brasa::new(store, NoEvidence, SystemClock, Policy::default());
        let rule = |text: &str| {
            (
                1,
                PortableEntry {
                    brasa: PORTABLE_VERSION,
                    profile: ProfileId::new(PROJECT_PROFILE).unwrap(),
                    tier: Tier::Semantic,
                    text: text.to_owned(),
                    pinned: false,
                },
            )
        };
        for (project, text) in [
            (
                "fogon",
                "Count carried review findings in every size estimate.",
            ),
            (
                "other",
                "Check every spec sentence about a bound against the code.",
            ),
        ] {
            let space = SpaceId::new(project).unwrap();
            let imported = brasa
                .import(&space, vec![rule(text)], "test")
                .await
                .unwrap();
            assert_eq!(imported.written.len(), 1);
        }
    });
    (dir, db)
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    /// The reply to `initialize`.
    hello: Value,
}

/// The server, with no Multica run in its environment: every run is untrusted (D66).
fn command(project: &str, db: &Path) -> Command {
    command_as(project, "fogon-1", db)
}

/// The same, for the agent named `agent`.
fn command_as(project: &str, agent: &str, db: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
    command
        .args(["serve", "--project", project])
        .args(["--agent", agent, "--db"])
        .arg(db);
    for key in [
        "MULTICA_TASK_ENV_FILE",
        "MULTICA_SERVER_URL",
        "MULTICA_TOKEN",
        "MULTICA_WORKSPACE_ID",
        "MULTICA_TASK_ID",
        "MULTICA_AGENT_ID",
        "BRASA_DB",
    ] {
        command.env_remove(key);
    }
    command
}

impl Session {
    fn start(project: &str, db: &Path) -> Self {
        Self::start_as(project, "fogon-1", db)
    }

    fn start_as(project: &str, agent: &str, db: &Path) -> Self {
        let mut child = command_as(project, agent, db)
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
fn it_is_the_fogon_memory_server_with_brasas_tools() {
    let (_dir, db) = seeded();
    let mut session = Session::start("fogon", &db);
    assert_eq!(
        session.hello["result"]["serverInfo"]["name"],
        "fogon-memory"
    );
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
            "outcomes",
            "recall",
            "reflect",
            "remember",
            "report_problem"
        ]
    );
}

/// The server for `project`, with the state database `state` for the problem reports.
fn start_with_state(project: &str, db: &Path, state: &Path) -> Session {
    let mut child = command(project, db)
        .arg("--state-db")
        .arg(state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the server starts");
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut session = Session {
        child,
        stdin,
        stdout,
        next_id: 1,
        hello: Value::Null,
    };
    session.hello = session.initialize();
    session
}

fn problems_of(state: &Path) -> Vec<(String, String, u32)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        use fogon_core::problem::application::ProblemStore;
        let store = fogon_sqlite::SqliteStateStore::open(state).await.unwrap();
        store
            .problems(None, None)
            .await
            .unwrap()
            .into_iter()
            .map(|p| (p.project, p.summary, p.count))
            .collect()
    })
}

#[test]
fn report_problem_answers_a_fixed_text_stores_for_the_servers_project_and_groups_repeats() {
    let (dir, db) = seeded();
    let state = dir.path().join("state.db");
    let mut session = start_with_state("fogon", &db, &state);
    let tools = session.request("tools/list", &json!({}));
    let tool = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "report_problem")
        .expect("the tool is listed")
        .clone();
    let description = tool["description"].as_str().unwrap();
    assert!(
        description.contains("Never include secret values"),
        "{description}"
    );
    let first = session.call(
        "report_problem",
        &json!({"kind": "credential", "summary": "GitHub token expired"}),
    );
    let again = session.call(
        "report_problem",
        &json!({"kind": "credential", "summary": "github token expired."}),
    );
    assert_eq!(text(&first), fogon_core::problem::domain::ACK);
    assert_eq!(text(&first), text(&again));
    assert_ne!(first["isError"], json!(true));
    assert_eq!(
        problems_of(&state),
        [("fogon".to_owned(), "GitHub token expired".to_owned(), 2)]
    );
    // An argument that names another project is refused: the project is the server's.
    let other = session.call(
        "report_problem",
        &json!({"kind": "other", "summary": "x", "project": "other"}),
    );
    assert_eq!(other["isError"], json!(true));
    assert_eq!(problems_of(&state).len(), 1);
}

#[test]
fn report_problem_without_a_state_database_says_nothing_was_kept() {
    let (_dir, db) = seeded();
    let mut session = Session::start("fogon", &db);
    let result = session.call("report_problem", &json!({"kind": "other", "summary": "x"}));
    assert_eq!(result["isError"], json!(true));
    assert!(text(&result).contains("final message"), "{result}");
}

#[test]
fn a_project_sees_its_own_rules_and_never_another_projects() {
    let (_dir, db) = seeded();
    let mut session = Session::start("fogon", &db);
    let found = session.call("recall", &json!({"query": "review findings estimate"}));
    assert!(
        text(&found).contains("Count carried review findings"),
        "{found}"
    );
    let other = session.call("recall", &json!({"query": "spec sentence bound code"}));
    assert!(
        !text(&other).contains("Check every spec sentence"),
        "{other}"
    );
}

/// S2: the agent is not the memory key; every session of the project reads the same rules.
#[test]
fn every_session_of_a_project_reads_the_same_rules() {
    let (_dir, db) = seeded();
    for agent in ["fogon-1", "fogon-2", "session-3"] {
        let mut session = Session::start_as("fogon", agent, &db);
        let found = session.call("recall", &json!({"query": "review findings estimate"}));
        assert!(
            text(&found).contains("Count carried review findings"),
            "{agent}: {found}"
        );
    }
    let mut other = Session::start("other", &db);
    let found = other.call("recall", &json!({"query": "review findings estimate"}));
    assert!(
        !text(&found).contains("Count carried review findings"),
        "{found}"
    );
}

#[test]
fn without_a_multica_run_the_run_is_untrusted() {
    let (_dir, db) = seeded();
    let mut session = Session::start("fogon", &db);
    let refused = session.call(
        "consolidate",
        &json!({"replaces": ["e1"], "text": "One merged rule."}),
    );
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(text(&refused).contains("untrusted text"), "{refused}");
}

#[test]
fn a_missing_database_is_created_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("memory.db");
    let mut session = Session::start("fogon", &db);
    let found = session.call("recall", &json!({"query": "anything"}));
    assert_ne!(found["isError"], true, "{found}");
    let mode = std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn bad_flags_exit_2_with_one_stderr_line_and_nothing_on_stdout() {
    let (dir, db) = seeded();
    let missing = dir.path().join("no-such-dir").join("memory.db");
    let cases: [(&str, &[&str], &Path); 2] = [("Bad Project", &[], &db), ("fogon", &[], &missing)];
    for (project, extra, path) in cases {
        let output = command(project, path)
            .args(extra)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{project} {extra:?}");
        assert_eq!(output.stdout, b"");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

/// FOGO-58 criterion 26: no listening socket. Outbound connections to Multica are allowed
/// (D66), so a socket may exist, but never one that accepts connections.
#[test]
#[cfg(target_os = "linux")]
fn the_process_opens_no_listening_socket() {
    let (_dir, db) = seeded();
    let session = Session::start("fogon", &db);
    let mut inodes = Vec::new();
    for fd in std::fs::read_dir(format!("/proc/{}/fd", session.child.id())).unwrap() {
        let target = std::fs::read_link(fd.unwrap().path()).unwrap();
        let target = target.to_string_lossy();
        if let Some(inode) = target
            .strip_prefix("socket:[")
            .and_then(|t| t.strip_suffix(']'))
        {
            inodes.push(inode.to_owned());
        }
    }
    let pid = session.child.id();
    for table in ["tcp", "tcp6", "unix"] {
        let text = std::fs::read_to_string(format!("/proc/{pid}/net/{table}")).unwrap();
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (listening, inode) = if table == "unix" {
                // Flags 00010000 is __SO_ACCEPTCON: a listening unix socket.
                (fields.get(3) == Some(&"00010000"), fields.get(6))
            } else {
                // State 0A is LISTEN.
                (fields.get(3) == Some(&"0A"), fields.get(9))
            };
            if listening {
                assert!(
                    !inode.is_some_and(|i| inodes.iter().any(|mine| mine == i)),
                    "{table}: {line}"
                );
            }
        }
    }
}

/// `fogon-mcp pack` with `args`, no Multica run in its environment, and a hook event on stdin.
fn pack(args: &[&str]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
    command.arg("pack").args(args);
    for key in [
        "MULTICA_TASK_ENV_FILE",
        "MULTICA_SERVER_URL",
        "MULTICA_TOKEN",
        "MULTICA_WORKSPACE_ID",
        "MULTICA_TASK_ID",
        "MULTICA_AGENT_ID",
    ] {
        command.env_remove(key);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The hook may exit before it reads stdin (no run, bad flags), so a broken pipe is not a failure.
    if let Err(error) = child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"hook_event_name":"UserPromptSubmit","prompt":"go"}"#)
    {
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

/// The turn hook (D64) never blocks the agent's turn: without a run, with a bad project and with a
/// budget out of range it prints nothing on stdout, one line on stderr, and exits 0.
#[test]
fn the_pack_hook_never_fails_the_turn() {
    let (_dir, db) = seeded();
    let db = db.to_str().unwrap();
    for args in [
        vec!["--project", "fogon", "--agent", "fogon", "--db", db],
        vec!["--project", "Bad Project", "--agent", "fogon", "--db", db],
        vec![
            "--project",
            "fogon",
            "--agent",
            "fogon",
            "--db",
            db,
            "--budget",
            "0",
        ],
    ] {
        let out = pack(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {stderr}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(stderr.lines().count(), 1, "{args:?}: {stderr}");
        assert!(stderr.contains("no context pack this turn"), "{stderr}");
    }
}

#[test]
fn a_budget_out_of_range_still_stops_the_server() {
    let (_dir, db) = seeded();
    let out = command("fogon", &db)
        .args(["--budget", "0"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// `fogon-mcp reflected` with `args` and the `Stop` event `event` on stdin, no Multica run.
fn reflected(args: &[&str], event: &str) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
    command.arg("reflected").args(args);
    for key in [
        "MULTICA_TASK_ENV_FILE",
        "MULTICA_SERVER_URL",
        "MULTICA_TOKEN",
        "MULTICA_WORKSPACE_ID",
        "MULTICA_TASK_ID",
        "MULTICA_AGENT_ID",
    ] {
        command.env_remove(key);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The hook may exit before reading its stdin (it decides from its flags first); a closed pipe
    // is then expected, anything else is a test failure.
    if let Err(error) = child.stdin.take().unwrap().write_all(event.as_bytes()) {
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

/// D71: the end-of-turn hook never traps a run. Without a run, with bad flags, or when a stop
/// hook already kept the turn going, it lets the turn end: no decision on stdout, exit 0.
#[test]
fn the_reflection_hook_never_traps_a_run() {
    let (_dir, db) = seeded();
    let db = db.to_str().unwrap();
    let good = ["--project", "fogon", "--agent", "fogon", "--db", db];
    let fresh = r#"{"hook_event_name":"Stop","stop_hook_active":false}"#;
    for (args, event, stderr_lines) in [
        (good.to_vec(), fresh, 1),
        (
            vec!["--project", "Bad Project", "--agent", "d", "--db", db],
            fresh,
            1,
        ),
        (vec!["--nope"], fresh, 1),
        (
            good.to_vec(),
            r#"{"hook_event_name":"Stop","stop_hook_active":true}"#,
            0,
        ),
    ] {
        let out = reflected(&args, event);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {stderr}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(stderr.lines().count(), stderr_lines, "{args:?}: {stderr}");
    }
}
