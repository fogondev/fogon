//! The Claude Code driver passes the provider conformance suite (D147): configured as the sandboxes
//! run it, with the guard and the run's MCP server.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::path::PathBuf;

use fogon_claude_code::{ClaudeCodeConfig, ClaudeCodeDriver, GuardConfig, agent_mcp_config};
use fogon_core::work::application::{PostMessage, RunTask};
use fogon_core::work::domain::{ClaimRequest, Origin};
use fogon_core::work::runtime::{Invocation, ProviderDriver};
use fogon_core::work::testing::driver_conformance::{DriverProbe, check};
use fogon_core::work::testing::{Harness, block_on};
use serde_json::Value;

struct ClaudeProbe(ClaudeCodeDriver);

fn after<'a>(invocation: &'a Invocation, flag: &str) -> Option<&'a str> {
    let at = invocation.args.iter().position(|arg| arg == flag)?;
    invocation.args.get(at + 1).map(String::as_str)
}

/// A flag's JSON, inline or in the run file it names.
fn json_of(invocation: &Invocation, flag: &str) -> Option<Value> {
    let value = after(invocation, flag)?;
    let text = if value.trim_start().starts_with('{') {
        value.to_owned()
    } else {
        invocation
            .files
            .iter()
            .find(|file| file.path.as_os_str() == value)?
            .content
            .clone()
    };
    serde_json::from_str(&text).ok()
}

impl DriverProbe for ClaudeProbe {
    fn driver(&self) -> &dyn ProviderDriver {
        &self.0
    }

    fn transcript(&self, session: &str) -> Vec<String> {
        [
            r#"{"type":"system","subtype":"init","cwd":"/work","session_id":"SESSION","tools":["Bash"],"model":"claude-haiku-5-5","permissionMode":"bypassPermissions","claude_code_version":"2.1.345"}"#,
            r#"{"type":"assistant","message":{"id":"msg_1","type":"message","role":"assistant","content":[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"git status"}}],"usage":{"input_tokens":3,"output_tokens":20}},"parent_tool_use_id":null,"session_id":"SESSION"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"result":"ok","session_id":"SESSION","usage":{"input_tokens":5,"output_tokens":24}}"#,
        ]
        .map(|line| line.replace("SESSION", session))
        .to_vec()
    }

    fn pre_tool_hook(&self, invocation: &Invocation) -> Option<String> {
        json_of(invocation, "--settings")?
            .pointer("/hooks/PreToolUse/0/hooks/0/command")?
            .as_str()
            .map(str::to_owned)
    }

    fn mcp_servers(&self, invocation: &Invocation) -> Vec<String> {
        json_of(invocation, "--mcp-config")
            .and_then(|config| config.get("mcpServers").cloned())
            .and_then(|servers| servers.as_object().map(|o| o.keys().cloned().collect()))
            .unwrap_or_default()
    }

    fn resumed(&self, invocation: &Invocation) -> Option<String> {
        after(invocation, "--resume").map(str::to_owned)
    }
}

fn task(harness: &Harness) -> RunTask {
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the login".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .unwrap();
    block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "local".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .unwrap()
    .unwrap()
}

#[test]
fn the_claude_code_driver_conforms() {
    let driver = ClaudeCodeDriver::new(ClaudeCodeConfig {
        mcp_config: Some(agent_mcp_config("/opt/fogon/bin/fogon-mcp")),
        sandbox_files_dir: Some(PathBuf::from("/run/fogon")),
        guard: Some(GuardConfig {
            program: "/opt/fogon/bin/fogon".to_owned(),
            open_commands: false,
            stack: Vec::new(),
        }),
        ..ClaudeCodeConfig::default()
    });
    let harness = Harness::new();
    assert_eq!(
        check(&ClaudeProbe(driver), &task(&harness)),
        Vec::<String>::new()
    );
}
