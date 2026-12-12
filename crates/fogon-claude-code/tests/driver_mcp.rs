//! T3.5 (S7, D144): the MCP servers an agent declares reach the run. `.mcp.json` (the run's
//! `--mcp-config`) holds `fogon` plus the declared servers with their secrets resolved from the
//! run's own; the guard policy of the run lists each server's tools; a missing secret or a
//! configuration with nowhere private to go refuses the turn; a conversation starts none.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fogon_claude_code::{ClaudeCodeConfig, ClaudeCodeDriver, GuardConfig};
use fogon_core::work::application::{OpenConversation, PostMessage, RunTask};
use fogon_core::work::domain::{
    AgentName, ClaimRequest, McpServer, McpTransport, Origin, SecretName, WorkspaceName,
};
use fogon_core::work::runtime::{Invocation, ProviderDriver, ToolAccess, Turn, TurnSecrets};
use fogon_core::work::testing::{Harness, block_on};
use serde_json::{Value, json};

const MCP: &str = r#"{"mcpServers":{"fogon":{"command":"fogon-mcp","args":["serve"]}}}"#;

fn acme() -> McpServer {
    McpServer {
        name: "acme".to_owned(),
        transport: McpTransport::Stdio {
            command: "npx".to_owned(),
            args: vec!["-y".to_owned(), "@acme/mcp".to_owned()],
            install: Some("npm i -g @acme/mcp".to_owned()),
        },
        secrets: vec![SecretName::new("ACME_TOKEN").unwrap()],
        tools: vec!["search".to_owned()],
    }
}

fn docs() -> McpServer {
    McpServer {
        name: "docs".to_owned(),
        transport: McpTransport::Http {
            url: "https://docs.example.com/mcp".to_owned(),
        },
        secrets: vec![SecretName::new("DOCS_KEY").unwrap()],
        tools: vec!["read".to_owned()],
    }
}

fn with_servers(servers: Vec<McpServer>) -> (Harness, RunTask) {
    let harness = Harness::new();
    let project = block_on(harness.plane.projects())
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let mut agent = block_on(
        harness
            .plane
            .agent(&project.workspace, &project.default_agent.unwrap()),
    )
    .unwrap()
    .unwrap();
    agent.mcp_servers = servers;
    block_on(harness.plane.put_agent(agent)).unwrap();
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Do it".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .unwrap();
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "local".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .unwrap()
    .unwrap();
    (harness, task)
}

fn secrets() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("ACME_TOKEN".to_owned(), "acme-value-1".to_owned()),
        ("DOCS_KEY".to_owned(), "docs-value-2".to_owned()),
    ])
}

fn access() -> ToolAccess {
    ToolAccess {
        url: "http://127.0.0.1:4100".to_owned(),
        secret: "run-secret".to_owned(),
    }
}

fn config(sandbox_dir: Option<&Path>, private_dir: Option<&Path>) -> ClaudeCodeConfig {
    ClaudeCodeConfig {
        mcp_config: Some(MCP.to_owned()),
        mcp_config_dir: private_dir.map(Path::to_path_buf),
        sandbox_files_dir: sandbox_dir.map(Path::to_path_buf),
        guard: Some(GuardConfig {
            program: "/opt/fogon/bin/fogon".to_owned(),
            open_commands: true,
            stack: vec![],
        }),
        ..ClaudeCodeConfig::default()
    }
}

fn invocation_with(
    config: ClaudeCodeConfig,
    task: &RunTask,
    values: &BTreeMap<String, String>,
) -> Result<Invocation, fogon_core::work::runtime::DriverError> {
    let access = access();
    ClaudeCodeDriver::new(config).invocation(&Turn {
        task,
        workdir: Path::new("/work/fogon/FOGO-1"),
        resume: None,
        session_lost: false,
        access: Some(&access),
        secrets: TurnSecrets::new(values),
    })
}

fn mcp_file(invocation: &Invocation) -> Value {
    let file = invocation
        .files
        .iter()
        .find(|f| f.path.to_string_lossy().contains("fogon-run-mcp-"))
        .expect("the MCP file");
    serde_json::from_str(&file.content).unwrap()
}

fn policy_file(invocation: &Invocation) -> Value {
    let file = invocation
        .files
        .iter()
        .find(|f| f.path.to_string_lossy().contains("fogon-run-policy-"))
        .expect("the policy file");
    serde_json::from_str(&file.content).unwrap()
}

#[test]
fn the_config_has_fogon_and_the_declared_servers_with_their_secrets_resolved() {
    let (_h, task) = with_servers(vec![acme(), docs()]);
    let invocation = invocation_with(
        config(Some(Path::new("/run/files")), None),
        &task,
        &secrets(),
    )
    .unwrap();
    let written = mcp_file(&invocation);
    let servers = written["mcpServers"].as_object().unwrap();
    assert_eq!(
        servers.keys().map(String::as_str).collect::<Vec<_>>(),
        ["acme", "docs", "fogon"]
    );
    assert_eq!(
        written["mcpServers"]["acme"],
        json!({
            "command": "npx", "args": ["-y", "@acme/mcp"],
            "env": {"ACME_TOKEN": "acme-value-1"}
        })
    );
    assert_eq!(
        written["mcpServers"]["docs"],
        json!({
            "type": "http", "url": "https://docs.example.com/mcp",
            "headers": {"Authorization": "Bearer docs-value-2"}
        })
    );
    // The run's gateway secret goes to `fogon` alone, never to a server the agent declared.
    assert_eq!(
        written["mcpServers"]["fogon"]["env"]["FOGON_RUN_SECRET"],
        "run-secret"
    );
    assert!(!servers["acme"].to_string().contains("run-secret"));
    assert!(!servers["docs"].to_string().contains("run-secret"));
    // Secrets are in the file only: not an argument, the environment or the prompt.
    let rest = format!(
        "{:?} {:?} {:?}",
        invocation.args, invocation.env, invocation.stdin
    );
    assert!(
        !rest.contains("acme-value-1") && !rest.contains("docs-value-2"),
        "{rest}"
    );
}

#[test]
fn the_policy_of_the_run_lists_the_tools_of_each_declared_server() {
    let (_h, task) = with_servers(vec![acme(), docs()]);
    let invocation = invocation_with(
        config(Some(Path::new("/run/files")), None),
        &task,
        &secrets(),
    )
    .unwrap();
    assert_eq!(
        policy_file(&invocation)["mcp"],
        json!({"acme": ["search"], "docs": ["read"]})
    );
}

#[test]
fn an_agent_without_servers_gets_exactly_todays_config_and_policy() {
    let (_h, task) = with_servers(vec![]);
    let invocation = invocation_with(
        config(Some(Path::new("/run/files")), None),
        &task,
        &BTreeMap::new(),
    )
    .unwrap();
    let written = mcp_file(&invocation);
    assert_eq!(
        written,
        json!({"mcpServers": {"fogon": {
            "command": "fogon-mcp", "args": ["serve"],
            "env": {
                "FOGON_GATEWAY_URL": "http://127.0.0.1:4100",
                "FOGON_RUN_ID": task.run.id.to_string(),
                "FOGON_RUN_SECRET": "run-secret"
            }
        }}})
    );
    assert!(policy_file(&invocation).get("mcp").is_none());
}

#[test]
fn a_secret_the_run_does_not_hold_refuses_the_turn_naming_it() {
    let (_h, task) = with_servers(vec![acme()]);
    let error = invocation_with(
        config(Some(Path::new("/run/files")), None),
        &task,
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(
        error.0.contains("ACME_TOKEN") && error.0.contains("acme"),
        "{error}"
    );
}

#[test]
fn credentials_are_never_passed_inline() {
    let (_h, task) = with_servers(vec![acme()]);
    let error = invocation_with(
        ClaudeCodeConfig {
            allow_unguarded: true,
            mcp_config: Some(MCP.to_owned()),
            ..ClaudeCodeConfig::default()
        },
        &task,
        &secrets(),
    )
    .unwrap_err();
    assert!(error.0.contains("private"), "{error}");
}

#[test]
fn servers_without_secrets_may_go_inline() {
    let mut open = acme();
    open.secrets.clear();
    let (_h, task) = with_servers(vec![open]);
    let invocation = invocation_with(
        ClaudeCodeConfig {
            allow_unguarded: true,
            mcp_config: Some(MCP.to_owned()),
            ..ClaudeCodeConfig::default()
        },
        &task,
        &BTreeMap::new(),
    )
    .unwrap();
    let at = invocation
        .args
        .iter()
        .position(|a| a == "--mcp-config")
        .unwrap();
    let inline: Value = serde_json::from_str(&invocation.args[at + 1]).unwrap();
    assert_eq!(inline["mcpServers"]["acme"]["command"], "npx");
}

#[test]
fn a_private_file_on_the_host_holds_the_declared_servers_too() {
    let (_h, task) = with_servers(vec![acme()]);
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    let invocation = invocation_with(config(None, Some(&private)), &task, &secrets()).unwrap();
    let at = invocation
        .args
        .iter()
        .position(|a| a == "--mcp-config")
        .unwrap();
    let path = PathBuf::from(&invocation.args[at + 1]);
    assert!(path.starts_with(&private));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        written["mcpServers"]["acme"]["env"]["ACME_TOKEN"],
        "acme-value-1"
    );
}

#[test]
fn servers_with_no_mcp_configuration_to_hold_them_refuse_the_turn() {
    let (_h, task) = with_servers(vec![acme()]);
    let error = invocation_with(
        ClaudeCodeConfig {
            allow_unguarded: true,
            ..ClaudeCodeConfig::default()
        },
        &task,
        &secrets(),
    )
    .unwrap_err();
    assert!(error.0.contains("MCP"), "{error}");
}

#[test]
fn a_conversation_turn_starts_none_of_the_declared_servers() {
    let harness = Harness::new();
    let project = block_on(harness.plane.projects())
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let name = project.default_agent.unwrap();
    let mut agent = block_on(harness.plane.agent(&project.workspace, &name))
        .unwrap()
        .unwrap();
    agent.mcp_servers = vec![acme()];
    block_on(harness.plane.put_agent(agent)).unwrap();
    let conversation = block_on(harness.plane.open_conversation(
        &WorkspaceName::default(),
        OpenConversation {
            agent: AgentName::new(name.as_str()).unwrap(),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .unwrap();
    block_on(harness.plane.post_conversation_message(
        &WorkspaceName::default(),
        &conversation.id,
        "hello",
    ))
    .unwrap();
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "local".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: true,
    }))
    .unwrap()
    .unwrap();
    assert_eq!(task.mcp_servers.len(), 0);
    let invocation = invocation_with(
        config(Some(Path::new("/run/files")), None),
        &task,
        &BTreeMap::new(),
    )
    .unwrap();
    let written = mcp_file(&invocation);
    assert_eq!(
        written["mcpServers"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["fogon"]
    );
    assert_eq!(policy_file(&invocation)["profile"], "talk");
}
