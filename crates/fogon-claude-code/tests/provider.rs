//! The Claude Code provider of the eval container (FOGO-59 AC 38, 41, 77): arguments, login probe,
//! stream lines against the provider emulator's example script, and the host-rendered install.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};
use fogon_claude_code::{
    ClaudeCodeProvider, ClaudeInstallRenderer, config_dir_of, install_from_source, read_source,
};
use fogon_core::evals::application::{AgentProvider, InstallRenderer};
use fogon_core::evals::domain::{StreamEvent, TurnMeter};
use fogon_core::factory::application::{BrigadePack, role_policy};
use fogon_core::factory::domain::StackCommands;
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::{Value, json};

const SCRIPT: &str = "../fogon-provider-emulator/examples/claude-turn.json";

fn rules() -> Vec<Value> {
    let text = std::fs::read_to_string(SCRIPT).unwrap();
    let script: Value = serde_json::from_str(&text).unwrap();
    script["rules"].as_array().unwrap().clone()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_turn_arguments_are_the_spec_ones_and_match_the_emulator_script() {
    let args = ClaudeCodeProvider.turn_args("Say hello", None, 5);
    assert_eq!(args[..2], ["-p", "Say hello"]);
    assert!(args.contains(&"stream-json".to_owned()));
    assert!(args.contains(&"--verbose".to_owned()));
    let rule = rules()
        .into_iter()
        .find(|r| r["args"][0] == "-p")
        .expect("a turn rule");
    assert_eq!(strings(&rule["args"]), args);

    let with_model = ClaudeCodeProvider.turn_args("m", Some("claude-sonnet-5-5"), 9);
    let at = with_model.iter().position(|a| a == "--model").unwrap();
    assert_eq!(with_model[at + 1], "claude-sonnet-5-5");
    let at = with_model.iter().position(|a| a == "--max-turns").unwrap();
    assert_eq!(with_model[at + 1], "9");
    let at = with_model
        .iter()
        .position(|a| a == "--permission-mode")
        .unwrap();
    assert_eq!(with_model[at + 1], "bypassPermissions");
}

#[test]
fn a_message_that_looks_like_a_flag_stays_a_message() {
    let args = ClaudeCodeProvider.turn_args("--dangerously-x", None, 1);
    assert!(!args[1].starts_with('-'));
}

#[test]
fn the_claude_config_dir_of_a_role_is_under_the_container_config() {
    assert_eq!(
        config_dir_of("developer"),
        "/eval/config/roles/developer/claude"
    );
}

#[test]
fn the_login_probe_is_the_auth_status_the_script_answers() {
    let probe = ClaudeCodeProvider.login_probe_args();
    assert_eq!(probe, ["auth", "status"]);
    assert!(rules().iter().any(|r| strings(&r["args"]) == probe));
    assert_eq!(ClaudeCodeProvider.name(), "claude");
}

#[test]
fn a_result_line_says_how_the_turn_ended_and_other_lines_say_nothing() {
    // The shape of a rejected login: no usage, an error and a text.
    let failed = r#"{"type":"result","subtype":"success","is_error":true,"error":"authentication_failed","result":"Invalid API key","usage":{}}"#;
    assert_eq!(
        ClaudeCodeProvider.result_text(failed).as_deref(),
        Some("authentication_failed: Invalid API key")
    );
    let only_text = r#"{"type":"result","is_error":false,"result":"done"}"#;
    assert_eq!(
        ClaudeCodeProvider.result_text(only_text).as_deref(),
        Some("done")
    );
    for line in [
        r#"{"type":"assistant","message":{"result":"x"}}"#,
        r#"{"type":"result","is_error":false}"#,
        r#"{"type":"result","result":7}"#,
        "not json at all, but it says \"result\"",
        "",
    ] {
        assert_eq!(ClaudeCodeProvider.result_text(line), None, "{line}");
    }
}

#[test]
fn the_script_stream_is_counted_once_per_message_and_matches_the_result_total() {
    let rule = rules()
        .into_iter()
        .find(|r| r["args"][0] == "-p")
        .expect("a turn rule");
    let mut meter = TurnMeter::new("claude");
    let mut others = 0;
    for line in rule["stdout"].as_str().unwrap().lines() {
        match ClaudeCodeProvider.parse_line(line).expect(line) {
            StreamEvent::Other => others += 1,
            event => meter.feed(event),
        }
    }
    assert_eq!(others, 2, "the init and the tool result cost nothing");
    // msg A counted once at its latest usage (1130), the subagent's message (10) counts.
    assert_eq!(meter.total(), 1140);
    assert_eq!(meter.unparsed(), 0);
    let models: Vec<_> = meter.usage().into_iter().map(|u| u.model).collect();
    assert_eq!(models, ["claude-haiku-5-5", "claude-sonnet-5-5"]);
}

#[test]
fn a_line_that_is_not_the_format_is_unparsed() {
    let usage = json!({"input_tokens": 1, "output_tokens": 1});
    let assistant = |id: &str| json!({"type": "assistant", "message": {"id": id, "usage": usage}});
    for id in [
        "", "msg_", "mid_abc", "msg_a b", "msg_é", "msg_a/b", "MSG_abc",
    ] {
        assert_eq!(
            ClaudeCodeProvider.parse_line(&assistant(id).to_string()),
            None,
            "{id:?}"
        );
    }
    assert!(
        ClaudeCodeProvider
            .parse_line(&assistant("msg_ok-1_A").to_string())
            .is_some()
    );
    for line in [
        "",
        "not json",
        "[]",
        r#"{"type": 7}"#,
        r#"{"no": "type"}"#,
        r#"{"type":"assistant"}"#,
        r#"{"type":"assistant","message":{"id":"msg_a"}}"#,
        r#"{"type":"assistant","message":{"id":"msg_a","usage":{"input_tokens":-1,"output_tokens":1}}}"#,
        r#"{"type":"assistant","message":{"id":"msg_a","usage":{"input_tokens":"1","output_tokens":1}}}"#,
        r#"{"type":"result"}"#,
    ] {
        assert_eq!(ClaudeCodeProvider.parse_line(line), None, "{line}");
    }
    assert_eq!(
        ClaudeCodeProvider.parse_line(r#"{"type":"stream_event"}"#),
        Some(StreamEvent::Other)
    );
}

fn renderer() -> ClaudeInstallRenderer {
    let stack = StackCommands::new(vec!["cargo".to_owned()]);
    let policies = ROLES
        .iter()
        .map(|role| {
            let doc = EmbeddedBrigadePack.role(*role).unwrap();
            role_policy(*role, &doc.permissions, &stack)
        })
        .collect();
    ClaudeInstallRenderer::new(policies, "/opt/fogon/bin/fogon", true)
}

#[test]
fn the_rendered_install_carries_the_roles_guard_policy() {
    let renderer = renderer();
    let files = renderer.expected("developer").unwrap();
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        [
            "roles/developer/policy.json",
            "roles/developer/claude/settings.json"
        ]
    );
    let settings: Value = serde_json::from_str(&files[1].1).unwrap();
    assert_eq!(
        settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        "/opt/fogon/bin/fogon guard --policy /eval/config/roles/developer/policy.json"
    );
    // D75: the container is the boundary; Claude Code's own OS sandbox is off in it.
    assert_eq!(settings["sandbox"]["enabled"], false);
    assert_eq!(settings["sandbox"]["failIfUnavailable"], false);
    // The permissions source carries the policy the guard reads, and the attribution flag.
    let source: Value = serde_json::from_str(&renderer.source("developer").unwrap()).unwrap();
    assert_eq!(source["attribution"], true);
    let policy: Value = serde_json::from_str(&files[0].1).unwrap();
    for key in [
        "role",
        "write",
        "deny_write",
        "commands",
        "multica",
        "network",
    ] {
        assert_eq!(source[key], policy[key], "{key}");
    }
    assert_eq!(policy["role"], "developer");
    assert!(
        policy["commands"]
            .as_array()
            .unwrap()
            .contains(&json!("cargo"))
    );
    assert!(renderer.expected("nobody").is_err());
    assert!(renderer.source("nobody").is_err());
}

fn installed_matches_expected(renderer: &ClaudeInstallRenderer, role: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let source = renderer.source(role).unwrap();
    install_from_source(role, &source, "/opt/fogon/bin/fogon", tmp.path()).unwrap();
    for (path, content) in renderer.expected(role).unwrap() {
        let on_disk = std::fs::read_to_string(tmp.path().join(&path)).unwrap();
        assert_eq!(on_disk, content, "{role}: {path}");
    }
}

#[test]
fn the_container_install_writes_exactly_what_the_host_rendered() {
    // AC 84.6: for every role, with and without the attribution flag, and for a candidate policy.
    let stack = StackCommands::new(vec!["cargo".to_owned()]);
    for attribution in [true, false] {
        let policies: Vec<_> = ROLES
            .iter()
            .map(|role| {
                let doc = EmbeddedBrigadePack.role(*role).unwrap();
                let mut policy = role_policy(*role, &doc.permissions, &stack);
                policy.commands.push("one-more-command".to_owned());
                policy
            })
            .collect();
        let renderer = ClaudeInstallRenderer::new(policies, "/opt/fogon/bin/fogon", attribution);
        for role in ROLES {
            installed_matches_expected(&renderer, role.id());
        }
    }
    for role in ROLES {
        installed_matches_expected(&renderer(), role.id());
    }
}

#[test]
fn the_container_install_refuses_a_source_of_another_role_or_a_symlink() {
    let renderer = renderer();
    let source = renderer.source("developer").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let wrong = install_from_source("architect", &source, "/opt/fogon/bin/fogon", tmp.path());
    assert!(wrong.is_err());
    let invalid = install_from_source("developer", "{}", "/opt/fogon/bin/fogon", tmp.path());
    assert!(invalid.is_err());
    // A planted symlink where a directory goes is never followed.
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), tmp.path().join("roles")).unwrap();
    let linked = install_from_source("developer", &source, "/opt/fogon/bin/fogon", tmp.path());
    assert!(linked.is_err());
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}

#[test]
fn the_source_directory_must_hold_exactly_one_regular_role_file() {
    let source = renderer().source("developer").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    assert!(read_source(tmp.path()).is_err(), "none");
    std::fs::write(tmp.path().join("developer.json"), &source).unwrap();
    assert_eq!(
        read_source(tmp.path()).unwrap(),
        ("developer".to_owned(), source.clone())
    );
    std::fs::write(tmp.path().join("architect.json"), &source).unwrap();
    assert!(read_source(tmp.path()).is_err(), "two");
    let linked = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(
        tmp.path().join("developer.json"),
        linked.path().join("developer.json"),
    )
    .unwrap();
    assert!(read_source(linked.path()).is_err(), "symlink");
    let odd = tempfile::tempdir().unwrap();
    std::fs::write(odd.path().join("..json"), &source).unwrap();
    assert!(read_source(odd.path()).is_err(), "not a role id");
}

#[test]
fn the_installed_policy_denies_claude_in_bash() {
    let harness = Harness::new();
    for role in ["developer", "architect", "devops"] {
        for command in ["claude -p x", "/usr/local/bin/claude -p x"] {
            harness.bash_blocked(role, command, "");
        }
    }
    // The installed policy is the rendered one: the guard reads exactly it.
    let rendered = renderer().expected("developer").unwrap()[0].1.clone();
    let policy: Value = serde_json::from_str(&rendered).unwrap();
    assert!(
        !policy["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c.as_str().is_some_and(|c| c.contains("claude")))
    );
    // And Claude Code itself is told to refuse it, on the host-built argv.
    let args = ClaudeCodeProvider.turn_args("m", None, 1);
    let at = args.iter().position(|a| a == "--disallowedTools").unwrap();
    assert_eq!(args[at + 1], "Bash(claude:*)");
}

#[test]
fn the_result_line_gives_the_turns_and_the_assistant_lines_the_tool_calls() {
    let usage = json!({"input_tokens": 5, "output_tokens": 5});
    let tool = |id: &str, name: &str, input: Value| json!({"type": "tool_use", "id": id, "name": name, "input": input});
    let first = json!({"type": "assistant", "message": {"id": "msg_a", "usage": usage, "content": [
        {"type": "text", "text": "hi"},
        tool("toolu_1", "Read", json!({"file_path": "/work/secret.txt"})),
        tool("toolu_2", "Bash", json!({"command": "multica issue comment add FOO-1 --content-stdin"})),
    ]}});
    let second = json!({"type": "assistant", "message": {"id": "msg_a", "usage": usage, "content": [
        tool("toolu_3", "Bash", json!({"command": "fogon handoff --status in_review"})),
        {"type": "tool_use", "name": "Write"},
    ]}});
    let result = json!({
        "type": "result", "num_turns": 12, "usage": {"input_tokens": 10, "output_tokens": 10}
    });
    let mut meter = TurnMeter::new("claude");
    for line in [first, second, result] {
        let event = ClaudeCodeProvider.parse_line(&line.to_string()).unwrap();
        meter.feed(event);
    }
    assert_eq!(meter.num_turns(), Some(12));
    assert_eq!(
        meter.tool_calls(),
        [
            "Read",
            "Bash: multica issue comment add",
            "Bash: fogon handoff"
        ]
    );
    let shown = format!("{:?}", meter.tool_calls());
    assert!(!shown.contains("secret") && !shown.contains("FOO-1") && !shown.contains("in_review"));
}

#[test]
fn a_result_without_turns_has_none_and_a_message_without_content_has_no_calls() {
    let result = r#"{"type":"result","usage":{"input_tokens":1,"output_tokens":1}}"#;
    assert_eq!(
        ClaudeCodeProvider.parse_line(result),
        Some(StreamEvent::Result {
            total: 2,
            num_turns: None
        })
    );
    let bare = r#"{"type":"assistant","message":{"id":"msg_a","usage":{"input_tokens":1,"output_tokens":1}}}"#;
    let Some(StreamEvent::Usage { calls, .. }) = ClaudeCodeProvider.parse_line(bare) else {
        panic!("a usage line")
    };
    assert_eq!(calls.len(), 0);
}

/// E-002: each side of an eval is rendered from its own pack, so only the side whose pack turns the
/// toggle on gets the hook, in the files the host expects and in the ones the container writes.
#[test]
fn the_turn_meter_is_rendered_only_for_a_policy_with_the_toggle_on() {
    let stack = StackCommands::new(vec!["cargo".to_owned()]);
    let doc = EmbeddedBrigadePack
        .role(fogon_core::factory::domain::Role::Developer)
        .unwrap();
    let policy = |on: bool| {
        let mut policy = role_policy(
            fogon_core::factory::domain::Role::Developer,
            &doc.permissions,
            &stack,
        );
        policy.turn_meter = on;
        policy
    };
    let settings = |renderer: &ClaudeInstallRenderer| {
        let files = renderer.expected("developer").unwrap();
        files
            .into_iter()
            .find(|(path, _)| path.ends_with("settings.json"))
            .unwrap()
            .1
    };
    let off = ClaudeInstallRenderer::new(vec![policy(false)], "/opt/fogon/bin/fogon", true);
    let on = ClaudeInstallRenderer::new(vec![policy(true)], "/opt/fogon/bin/fogon", true);
    assert!(!settings(&off).contains("PostToolUse"));
    assert!(settings(&on).contains("/opt/fogon/bin/fogon turn-meter"));
    // The source the host stages is unchanged when off, and the container writes what is expected.
    assert!(!off.source("developer").unwrap().contains("turn_meter"));
    let source = on.source("developer").unwrap();
    assert!(source.contains("\"turn_meter\": true"));
    let tmp = tempfile::tempdir().unwrap();
    install_from_source("developer", &source, "/opt/fogon/bin/fogon", tmp.path()).unwrap();
    for (relative, content) in on.expected("developer").unwrap() {
        assert_eq!(
            std::fs::read_to_string(tmp.path().join(&relative)).unwrap(),
            content,
            "{relative}"
        );
    }
}
