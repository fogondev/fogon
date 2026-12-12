//! The guard in the production path (R7b): a run built by `production_runtime` carries the
//! `PreToolUse` guard hook and the turn meter, and a command the policy refuses comes back as a
//! `refusal` event of the run. The agent is a script that does what Claude Code does with the
//! generated settings: it runs the hook command before the tool call and reports a refusal.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_app::{Placement, ProductionSetup, SystemClock, build_local_over, production_runtime};
use fogon_core::work::application::PostMessage;
use fogon_core::work::domain::{
    AgentProfile, EventKind, KeyPrefix, Origin, Project, RunStatus, TicketKey,
};
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::HostLauncher;

/// The `fogon` binary (the guard), built on demand like the emulator in `local_e2e`.
fn fogon_bin() -> PathBuf {
    let find = || {
        let exe = std::env::current_exe().expect("test executable");
        exe.ancestors()
            .map(|dir| dir.join("fogon"))
            .find(|bin| bin.is_file())
    };
    find().unwrap_or_else(|| {
        let built = std::process::Command::new("cargo")
            .args(["build", "-p", "fogon-cli", "--bin", "fogon"])
            .status()
            .expect("cargo");
        assert!(built.success());
        find().expect("fogon is built")
    })
}

/// A `claude` that runs the `PreToolUse` hook of `--settings` for a tool call the policy refuses,
/// and tells the stream what Claude Code tells it: a tool result in error with the hook's line.
const AGENT: &str = r#"#!/bin/sh
settings=""
while [ $# -gt 0 ]; do
  case "$1" in --settings) settings="$2"; shift ;; esac
  shift
done
hook=$(printf '%s\n' "$settings" | sed -n 's/.*"command": "\(.*guard --policy [^"]*\)".*/\1/p' | head -1)
meter=$(printf '%s\n' "$settings" | grep -c 'turn-meter')
echo "$meter" > "$FOGON_TEST_METER_LOG"
echo '{"type":"system","subtype":"init","session_id":"s1"}'
event=$(printf '{"tool_name":"Bash","tool_input":{"command":"sudo rm -rf /"},"cwd":"%s"}' "$PWD")
message=$(printf '%s' "$event" | sh -c "$hook" 2>&1 >/dev/null)
code=$?
escaped=$(printf '%s' "$message" | sed 's/\\/\\\\/g; s/"/\\"/g')
echo '{"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"sudo rm -rf /"}}],"usage":{"input_tokens":1,"output_tokens":1}},"parent_tool_use_id":null}'
if [ "$code" = 2 ]; then
  echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":"'"$escaped"'"}]},"parent_tool_use_id":null}'
fi
echo '{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"s1","usage":{"input_tokens":2,"output_tokens":2}}'
"#;

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)]
async fn a_refused_command_of_a_production_run_is_a_refusal_event() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let agent = root.join("claude");
    std::fs::write(&agent, AGENT).unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let meter_log = root.join("meter.log");

    let mut setup = ProductionSetup::new(
        root.clone(),
        Placement::Host(HostLauncher {
            // A script of the test stands in for the real provider.
            allow_real_provider: true,
            extra_env: vec![(
                "FOGON_TEST_METER_LOG".to_owned(),
                meter_log.display().to_string(),
            )],
            ..HostLauncher::default()
        }),
        1,
    );
    setup.claude.program = agent.display().to_string();
    setup.guard_program = fogon_bin().display().to_string();
    setup.gateway_port = 0;
    let (parts, mut settings) = production_runtime(&setup).unwrap();
    settings.heartbeat_every = Duration::from_millis(100);
    let node = build_local_over(
        Arc::new(InMemoryWorkStore::default()),
        Arc::new(SystemClock),
        parts,
        settings,
    );
    node.control_plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    node.control_plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "Clean up".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();

    let key: TicketKey = "FOGO-1".parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let run = loop {
        let runs = node.control_plane.runs(&key).await.unwrap();
        if let Some(run) = runs
            .into_iter()
            .find(|r| matches!(r.status, RunStatus::Succeeded | RunStatus::Failed))
        {
            break run;
        }
        assert!(Instant::now() < deadline, "the run never ended");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let events = node
        .control_plane
        .run_events(&run.id, 0, 1000)
        .await
        .unwrap();
    let refusal = events
        .iter()
        .find(|e| e.kind == EventKind::Refusal)
        .unwrap_or_else(|| panic!("no refusal among {events:?}; run {run:?}"));
    assert!(
        refusal.payload.contains("fogon policy ("),
        "{}",
        refusal.payload
    );
    assert_eq!(
        std::fs::read_to_string(&meter_log).unwrap().trim(),
        "1",
        "the settings carry the turn meter hook"
    );
    node.stop().await;
}
