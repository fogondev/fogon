//! T5.2 (S9): the invocation of a conversation turn. The second turn resumes the first turn's
//! session, the prompt is a conversation's and not a ticket's, and the guard of the turn is the
//! closed `talk` profile.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::path::{Path, PathBuf};

use fogon_claude_code::{ClaudeCodeConfig, ClaudeCodeDriver, GuardConfig};
use fogon_core::work::application::{Completion, OpenConversation, RunTask};
use fogon_core::work::domain::{AgentName, ClaimRequest, TicketResult, WorkspaceName};
use fogon_core::work::runtime::{ProviderDriver, ToolAccess, Turn, TurnSecrets};
use fogon_core::work::testing::{Harness, block_on};

const RUNTIME: &str = "local";

fn claim(harness: &Harness) -> RunTask {
    block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: RUNTIME.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: true,
    }))
    .unwrap()
    .expect("a turn")
}

fn say(harness: &Harness, id: &fogon_core::work::domain::ConversationId, text: &str) {
    block_on(
        harness
            .plane
            .post_conversation_message(&WorkspaceName::default(), id, text),
    )
    .unwrap();
}

fn guarded() -> ClaudeCodeDriver {
    ClaudeCodeDriver::new(ClaudeCodeConfig {
        mcp_config: Some(
            r#"{"mcpServers":{"fogon":{"command":"fogon-mcp","args":["serve"]}}}"#.to_owned(),
        ),
        sandbox_files_dir: Some(PathBuf::from("/run/fogon-run-files")),
        guard: Some(GuardConfig {
            program: "/opt/fogon/bin/fogon".to_owned(),
            open_commands: true,
            stack: vec!["cargo".to_owned()],
        }),
        ..ClaudeCodeConfig::default()
    })
}

fn turn<'a>(task: &'a RunTask, access: Option<&'a ToolAccess>) -> Turn<'a> {
    Turn {
        task,
        workdir: Path::new("/work/fogon/fogon-agent/talk-c"),
        resume: task.session.as_deref(),
        session_lost: false,
        access,
        secrets: TurnSecrets::default(),
    }
}

#[test]
fn the_second_turn_resumes_the_session_the_first_one_recorded() {
    let harness = Harness::new();
    let conversation = block_on(harness.plane.open_conversation(
        &WorkspaceName::default(),
        OpenConversation {
            agent: AgentName::new("fogon-agent").unwrap(),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .unwrap();
    say(&harness, &conversation.id, "How does the sync work?");
    let first = claim(&harness);
    let invocation = guarded().invocation(&turn(&first, None)).unwrap();
    assert!(
        !invocation.args.iter().any(|a| a == "--resume"),
        "{:?}",
        invocation.args
    );
    let stdin = invocation.stdin.clone().unwrap();
    assert!(
        stdin.contains("Conversation about the project fogon"),
        "{stdin}"
    );
    assert!(stdin.contains("How does the sync work?"));
    assert!(
        !stdin.contains("Ticket "),
        "a conversation is not a ticket: {stdin}"
    );

    block_on(harness.plane.start(&first.run.id, RUNTIME)).unwrap();
    let mut done = Completion::succeeded();
    done.outcome.session = Some("sess-1".to_owned());
    done.result = Some(TicketResult {
        summary: "By applying the model".to_owned(),
        pull_requests: vec![],
    });
    block_on(harness.plane.complete(&first.run.id, RUNTIME, done)).unwrap();

    say(&harness, &conversation.id, "And on failure?");
    let second = claim(&harness);
    let invocation = guarded().invocation(&turn(&second, None)).unwrap();
    let at = invocation
        .args
        .iter()
        .position(|a| a == "--resume")
        .expect("--resume");
    assert_eq!(invocation.args[at + 1], "sess-1");
    let stdin = invocation.stdin.unwrap();
    assert_eq!(
        stdin, "Message:\nAnd on failure?",
        "only what was written since"
    );
}

#[test]
fn a_turn_runs_under_the_talk_guard_with_the_write_tools_disallowed_and_read_only_mcp() {
    let harness = Harness::new();
    let conversation = block_on(harness.plane.open_conversation(
        &WorkspaceName::default(),
        OpenConversation {
            agent: AgentName::new("fogon-agent").unwrap(),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .unwrap();
    say(&harness, &conversation.id, "hi");
    let task = claim(&harness);
    let access = ToolAccess {
        url: "http://host.docker.internal:4100".to_owned(),
        secret: "s3cret".to_owned(),
    };
    let invocation = guarded().invocation(&turn(&task, Some(&access))).unwrap();

    let at = invocation
        .args
        .iter()
        .position(|a| a == "--disallowedTools")
        .unwrap();
    for tool in [
        "Write",
        "Edit",
        "MultiEdit",
        "NotebookEdit",
        "Bash(claude:*)",
    ] {
        assert!(
            invocation.args[at + 1].split(',').any(|t| t == tool),
            "{tool}"
        );
    }
    let policy = invocation
        .files
        .iter()
        .find(|f| f.path.display().to_string().contains("fogon-run-policy-"))
        .expect("the policy file");
    let policy: serde_json::Value = serde_json::from_str(&policy.content).unwrap();
    assert_eq!(policy["profile"], "talk");
    assert_eq!(
        policy["open_commands"],
        serde_json::Value::Null,
        "never open in a conversation"
    );
    let mcp = invocation
        .files
        .iter()
        .find(|f| f.path.display().to_string().contains("fogon-run-mcp-"))
        .expect("the mcp file");
    assert!(
        mcp.content.contains("\"FOGON_TALK\":\"1\""),
        "{}",
        mcp.content
    );
}

#[test]
fn a_ticket_run_keeps_its_policy_and_its_tools() {
    use fogon_core::work::application::PostMessage;
    use fogon_core::work::domain::Origin;
    let harness = Harness::new();
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the login".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .unwrap();
    let task = claim(&harness);
    let access = ToolAccess {
        url: "http://host.docker.internal:4100".to_owned(),
        secret: "s3cret".to_owned(),
    };
    let invocation = guarded().invocation(&turn(&task, Some(&access))).unwrap();
    let policy = invocation
        .files
        .iter()
        .find(|f| f.path.display().to_string().contains("fogon-run-policy-"))
        .unwrap();
    assert!(
        !policy.content.contains("\"profile\""),
        "{}",
        policy.content
    );
    let at = invocation
        .args
        .iter()
        .position(|a| a == "--disallowedTools")
        .unwrap();
    assert_eq!(invocation.args[at + 1], "Bash(claude:*)");
    let mcp = invocation
        .files
        .iter()
        .find(|f| f.path.display().to_string().contains("fogon-run-mcp-"))
        .unwrap();
    assert!(!mcp.content.contains("FOGON_TALK"));
}

#[test]
fn a_turn_without_a_guard_does_not_start() {
    let harness = Harness::new();
    let conversation = block_on(harness.plane.open_conversation(
        &WorkspaceName::default(),
        OpenConversation {
            agent: AgentName::new("fogon-agent").unwrap(),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .unwrap();
    say(&harness, &conversation.id, "hi");
    let task = claim(&harness);
    let unguarded = ClaudeCodeDriver::new(ClaudeCodeConfig::default());
    let error = unguarded.invocation(&turn(&task, None)).unwrap_err();
    assert!(
        error.to_string().contains("needs the command guard"),
        "{error}"
    );
}
