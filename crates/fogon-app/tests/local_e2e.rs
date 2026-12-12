//! Local mode end to end (R2 exit criteria): a message becomes a ticket and a run, the local
//! runtime claims it, launches the Claude Code driver's command through the host launcher with
//! `fogon-provider-emulator` as the agent, stores the events in order and moves the ticket; the
//! second message resumes the session; cancel and the limit stop the process.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_app::{
    ClaudeCodeSetup, LauncherKind, LocalNode, RuntimeSettings, SystemClock, build_local_over,
    claude_code_parts,
};
use fogon_claude_code::ClaudeCodeConfig;
use fogon_core::work::application::PostMessage;
use fogon_core::work::domain::{
    AgentProfile, EventKind, KeyPrefix, Origin, Project, Run, RunStatus, TicketKey, TicketStatus,
};
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::HostLauncher;
use serde_json::{Value, json};

// ---- the agent's stream, as the emulator prints it

fn line(value: &Value) -> String {
    format!("{value}\n")
}

fn init(session: &str) -> String {
    line(&json!({"type":"system","subtype":"init","session_id":session}))
}

fn text(id: &str, text: &str, output: u64) -> String {
    line(
        &json!({"type":"assistant","message":{"id":id,"role":"assistant",
        "content":[{"type":"text","text":text}],
        "usage":{"input_tokens":10,"output_tokens":output}},"parent_tool_use_id":null}),
    )
}

fn tool_use(id: &str, call: &str, command: &str) -> String {
    line(
        &json!({"type":"assistant","message":{"id":id,"role":"assistant",
        "content":[{"type":"tool_use","id":call,"name":"Bash","input":{"command":command}}],
        "usage":{"input_tokens":10,"output_tokens":3}},"parent_tool_use_id":null}),
    )
}

fn tool_result(call: &str, content: &str) -> String {
    line(&json!({"type":"user","message":{"role":"user",
        "content":[{"type":"tool_result","tool_use_id":call,"content":content}]},
        "parent_tool_use_id":null}))
}

fn done(session: &str, result: &str) -> String {
    line(
        &json!({"type":"result","subtype":"success","is_error":false,"result":result,
        "session_id":session,"usage":{"input_tokens":30,"output_tokens":17}}),
    )
}

fn resume_not_found(session: &str) -> String {
    line(
        &json!({"type":"result","subtype":"error_during_execution","is_error":true,
        "session_id":session,"usage":{"input_tokens":0,"output_tokens":0},
        "errors":[format!("No conversation found with session ID: {session}")],
        "startup_failure_reason":"resume_target_not_found"}),
    )
}

// ---- the scene

fn emulator() -> PathBuf {
    let find = || {
        let exe = std::env::current_exe().expect("test executable");
        exe.ancestors()
            .map(|dir| dir.join("fogon-provider-emulator"))
            .find(|bin| bin.is_file())
    };
    find().unwrap_or_else(|| {
        let built = std::process::Command::new("cargo")
            .args(["build", "-p", "fogon-provider-emulator"])
            .status()
            .expect("cargo");
        assert!(built.success());
        find().expect("the emulator is built")
    })
}

/// The system clock plus an offset the test moves: a limit is crossed by moving time, not by
/// waiting for it, so a loaded machine cannot make the test slow or flaky.
#[derive(Default)]
struct SteppedClock(std::sync::atomic::AtomicI64);

impl SteppedClock {
    fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, std::sync::atomic::Ordering::SeqCst);
    }
}

impl fogon_core::work::application::Clock for SteppedClock {
    fn now_ms(&self) -> i64 {
        SystemClock.now_ms() + self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

struct Scene {
    dir: tempfile::TempDir,
    node: LocalNode,
    clock: Arc<SteppedClock>,
}

impl Scene {
    fn log(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.dir.path().join("emulator.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| {
                let v: Value = serde_json::from_str(l).unwrap();
                v["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| a.as_str().unwrap().to_owned())
                    .collect()
            })
            .collect()
    }
}

struct Options {
    limit_minutes: Option<u32>,
    limit_percent: u32,
    /// A program to run instead of the emulator (it gets the same invocation).
    program: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            limit_minutes: None,
            limit_percent: 120,
            program: None,
        }
    }
}

async fn scene(rules: &[Value], options: Options) -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let bin = root.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::os::unix::fs::symlink(emulator(), bin.join("claude")).unwrap();
    let script = root.join("script.json");
    std::fs::write(
        &script,
        json!({"version":1,"log":root.join("emulator.log"),"rules":rules}).to_string(),
    )
    .unwrap();
    let mut settings = RuntimeSettings::new("local");
    settings.heartbeat_every = Duration::from_millis(100);
    settings.executor.limit_percent = options.limit_percent;
    // A test's own script stands in for the agent: only that is let through the host's
    // bypass-permissions rule (the emulator needs no flag).
    let own_program = options.program.is_some();
    let parts = claude_code_parts(ClaudeCodeSetup {
        root: root.join("runtime"),
        repos: std::collections::BTreeMap::new(),
        launcher: LauncherKind::Host(HostLauncher {
            extra_env: vec![(
                "FOGON_PROVIDER_EMULATOR_SCRIPT".to_owned(),
                script.display().to_string(),
            )],
            allow_real_provider: own_program,
            ..HostLauncher::default()
        }),
        claude: ClaudeCodeConfig {
            program: options
                .program
                .unwrap_or_else(|| bin.join("claude"))
                .display()
                .to_string(),
            allow_unguarded: true,
            ..ClaudeCodeConfig::default()
        },
        git_env: Vec::new(),
    });
    let clock = Arc::new(SteppedClock::default());
    let node = build_local_over(
        Arc::new(InMemoryWorkStore::default()),
        clock.clone(),
        parts,
        settings,
    );
    let mut profile = AgentProfile::new("claude-code");
    profile.limits_minutes = options.limit_minutes;
    node.control_plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            profile,
        ))
        .await
        .unwrap();
    Scene { dir, node, clock }
}

async fn post(scene: &Scene, message: &str, ticket: Option<&str>) {
    scene
        .node
        .control_plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: ticket.map(|key| key.parse::<TicketKey>().unwrap()),
            text: message.to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
}

async fn eventually<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    // The condition is polled, never slept on. A healthy run takes well under a second, so the
    // deadline is tight: a claim or a start that stalls is a bug to catch, not slowness to absorb.
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn runs(scene: &Scene) -> Vec<Run> {
    scene
        .node
        .control_plane
        .runs(&"FOGO-1".parse().unwrap())
        .await
        .unwrap()
}

async fn wait_run(scene: &Scene, index: usize, status: RunStatus) -> Run {
    let what = format!("run {index} to be {status:?}");
    eventually(&what, || async {
        runs(scene)
            .await
            .get(index)
            .is_some_and(|r| r.status == status)
    })
    .await;
    runs(scene).await.remove(index)
}

async fn ticket_status(scene: &Scene) -> TicketStatus {
    scene
        .node
        .control_plane
        .ticket(&"FOGO-1".parse().unwrap())
        .await
        .unwrap()
        .status
}

fn rule(args_contain: &[&str], stdout: &str, exit: u64) -> Value {
    json!({"args_contain": args_contain, "stdout": stdout, "exit": exit})
}

// ---- the criteria

#[tokio::test(flavor = "multi_thread")]
async fn a_message_becomes_a_ticket_its_events_are_stored_in_order_and_the_second_resumes_the_session()
 {
    let first = [
        init("emu-session-1"),
        text("msg_1", "looking", 5),
        tool_use("msg_2", "toolu_1", "git status --short"),
        tool_result("toolu_1", "M src/lib.rs"),
        text("msg_3", "first answer", 9),
        done("emu-session-1", "first answer"),
    ]
    .concat();
    let second = [
        init("emu-session-1"),
        text("msg_4", "second answer", 6),
        done("emu-session-1", "second answer"),
    ]
    .concat();
    let scene = scene(
        &[
            rule(&["--resume", "emu-session-1"], &second, 0),
            rule(&["-p"], &first, 0),
        ],
        Options::default(),
    )
    .await;

    post(&scene, "Fix the login\nit fails on Safari", None).await;
    let run = wait_run(&scene, 0, RunStatus::Succeeded).await;
    assert_eq!(ticket_status(&scene).await, TicketStatus::InReview);
    assert_eq!(run.session_out.as_deref(), Some("emu-session-1"));
    assert_eq!(run.usage.output_tokens, 17);

    let events = scene
        .node
        .control_plane
        .run_events(&run.id, 0, 1000)
        .await
        .unwrap();
    let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
    assert_eq!(
        seqs,
        (1..=events.len() as u64).collect::<Vec<_>>(),
        "no gap, in order"
    );
    let kinds: Vec<EventKind> = events
        .iter()
        .map(|e| e.kind)
        .filter(|kind| *kind != EventKind::Usage)
        .collect();
    assert_eq!(
        kinds,
        [
            EventKind::Session,
            EventKind::Text,
            EventKind::ToolUse,
            EventKind::ToolResult,
            EventKind::Text
        ]
    );
    let ticket = scene
        .node
        .control_plane
        .ticket(&"FOGO-1".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(ticket.session.unwrap().id, "emu-session-1");
    assert_eq!(ticket.result.unwrap().summary, "first answer");

    post(&scene, "Also check Firefox", Some("FOGO-1")).await;
    let second_run = wait_run(&scene, 1, RunStatus::Succeeded).await;
    assert_eq!(second_run.session_out.as_deref(), Some("emu-session-1"));
    let log = scene.log();
    assert_eq!(log.len(), 2);
    assert!(
        !log[0].contains(&"--resume".to_owned()),
        "the first turn is fresh"
    );
    let at = log[1]
        .iter()
        .position(|a| a == "--resume")
        .expect("--resume");
    assert_eq!(log[1][at + 1], "emu-session-1");
    scene.node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_stops_the_agent_and_cancels_the_run() {
    let slow = json!({"args_contain":["-p"],"sleep_ms":30_000,"stdout":init("s"),"exit":0});
    let scene = scene(&[slow], Options::default()).await;
    post(&scene, "Take your time", None).await;
    wait_run(&scene, 0, RunStatus::Running).await;
    let began = Instant::now();
    scene
        .node
        .control_plane
        .cancel_ticket(&"FOGO-1".parse().unwrap())
        .await
        .unwrap();
    wait_run(&scene, 0, RunStatus::Cancelled).await;
    assert!(
        began.elapsed() < Duration::from_secs(15),
        "the agent did not run to its end"
    );
    assert_eq!(ticket_status(&scene).await, TicketStatus::Cancelled);
    scene.node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_past_its_limit_is_cut_and_fails_with_limit_exceeded() {
    let slow = json!({"args_contain":["-p"],"sleep_ms":30_000,"stdout":init("s"),"exit":0});
    // One minute at 1% is 600 ms of the runtime's clock, which the test moves.
    let scene = scene(
        &[slow],
        Options {
            limit_minutes: Some(1),
            limit_percent: 1,
            ..Options::default()
        },
    )
    .await;
    post(&scene, "Take your time", None).await;
    // Time moves until the run is cut (the check ticks every 250 ms of real time); each step is
    // far below the 60 s lease, so nothing else expires.
    eventually("the run to be cut by its limit", || async {
        scene.clock.advance(500);
        runs(&scene)
            .await
            .first()
            .is_some_and(|r| r.status == RunStatus::Failed)
    })
    .await;
    let run = wait_run(&scene, 0, RunStatus::Failed).await;
    assert_eq!(run.failure.unwrap().code, "limit_exceeded");
    assert_eq!(ticket_status(&scene).await, TicketStatus::Blocked);
    scene.node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_does_not_exist_is_relaunched_fresh() {
    let fresh = [init("dead"), text("msg_1", "hi", 4), done("dead", "hi")].concat();
    let missing = rule(&["--resume", "dead"], &resume_not_found("dead"), 1);
    let scene = scene(&[missing, rule(&["-p"], &fresh, 0)], Options::default()).await;
    post(&scene, "first", None).await;
    wait_run(&scene, 0, RunStatus::Succeeded).await;
    post(&scene, "second", Some("FOGO-1")).await;
    let second = wait_run(&scene, 1, RunStatus::Succeeded).await;
    assert_eq!(second.status, RunStatus::Succeeded);
    let log = scene.log();
    let resumed: Vec<bool> = log
        .iter()
        .map(|a| a.contains(&"--resume".to_owned()))
        .collect();
    assert_eq!(
        resumed,
        [false, true, false],
        "fresh, resume (missing), fresh again"
    );
    scene.node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_fails_blocks_the_ticket_and_says_why() {
    let broken = json!({"args_contain":["-p"],"stderr":"boom: not logged in\n","exit":1});
    let scene = scene(&[broken], Options::default()).await;
    post(&scene, "x", None).await;
    let run = wait_run(&scene, 0, RunStatus::Failed).await;
    let failure = run.failure.unwrap();
    assert_eq!(failure.code, "agent_failed");
    assert!(failure.text.contains("boom"), "{}", failure.text);
    assert_eq!(ticket_status(&scene).await, TicketStatus::Blocked);
    scene.node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_gets_the_prompt_on_stdin_and_orchestration_variables_only() {
    let out = tempfile::tempdir().unwrap();
    let agent = out.path().join("agent.sh");
    std::fs::write(
        &agent,
        format!(
            "#!/bin/sh\nenv | sed 's/=.*//' | sort > {dir}/env.txt\ncat > {dir}/stdin.txt\n\
             pwd > {dir}/cwd.txt\nprintf '%s\\n' '{result}'\n",
            dir = out.path().display(),
            result = done("s", "ok").trim()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let scene = scene(
        &[],
        Options {
            program: Some(agent),
            ..Options::default()
        },
    )
    .await;
    post(&scene, "Say hi", None).await;
    wait_run(&scene, 0, RunStatus::Succeeded).await;
    let names = std::fs::read_to_string(out.path().join("env.txt")).unwrap();
    let names: Vec<&str> = names.lines().collect();
    for expected in ["FOGON_PROJECT", "FOGON_RUN_ID", "FOGON_TICKET"] {
        assert!(names.contains(&expected), "{expected} in {names:?}");
    }
    assert!(
        names.iter().all(|name| name.starts_with("FOGON_")
            || [
                "PATH", "HOME", "LANG", "TMPDIR", "PWD", "SHLVL", "_", "OLDPWD"
            ]
            .contains(name)),
        "{names:?}"
    );
    let stdin = std::fs::read_to_string(out.path().join("stdin.txt")).unwrap();
    assert!(stdin.contains("Ticket FOGO-1: Say hi"), "{stdin}");
    let cwd = std::fs::read_to_string(out.path().join("cwd.txt")).unwrap();
    // The run works in the directory of its agent (T2.2): the project's default one here.
    assert!(
        cwd.trim()
            .ends_with("/runtime/work/fogon/fogon-agent/FOGO-1"),
        "{cwd}"
    );
    scene.node.stop().await;
}
