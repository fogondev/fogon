//! The run executor through its public steps, over the in-memory control plane and the doubles.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;

use super::testing::{Script, ScriptedLauncher, StubDriver, StubWorkspace};
use super::*;
use crate::work::application::{
    Completion, EventsAck, HeartbeatReply, NoopQueueWaker, OpenConversation, PostMessage, RunTask,
    WorkError,
};
use crate::work::domain::{
    AgentName, Author, ClaimRequest, DomainError, EventKind, McpServer, McpTransport, Origin, Run,
    RunEvent, RunId, RunStatus, TicketKey, TicketStatus, WorkspaceName,
};
use crate::work::testing::{Harness, block_on};

struct Rig {
    harness: Harness,
    executor: RunExecutor,
    launcher: Arc<ScriptedLauncher>,
    link: Arc<dyn RuntimeLink>,
}

fn local_link(harness: &Harness) -> Arc<dyn RuntimeLink> {
    Arc::new(LocalLink::new(
        harness.plane.clone(),
        "local",
        Arc::new(NoopQueueWaker),
    ))
}

fn rig(harness: Harness, scripts: Vec<Script>) -> Rig {
    let link = local_link(&harness);
    rig_with(harness, scripts, link, None)
}

fn rig_with(
    harness: Harness,
    scripts: Vec<Script>,
    link: Arc<dyn RuntimeLink>,
    refuse: Option<&str>,
) -> Rig {
    let launcher = Arc::new(ScriptedLauncher::new(scripts));
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: launcher.clone(),
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: refuse.map(str::to_owned),
            }),
            clock: harness.clock.clone(),
            gateway: None,
        },
        ExecutorConfig::default(),
    );
    Rig {
        harness,
        executor,
        launcher,
        link,
    }
}

fn post(rig: &Rig, text: &str, ticket: Option<&str>) {
    block_on(rig.harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: ticket.map(|key| key.parse::<TicketKey>().expect("key")),
        text: text.to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
}

fn claim(rig: &Rig) -> RunTask {
    block_on(rig.link.claim(&ClaimRequest {
        runtime: "local".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: true,
    }))
    .expect("claim")
    .expect("a task")
}

fn active(begun: Begun) -> ActiveRun {
    match begun {
        Begun::Running(active) => *active,
        Begun::Ended(run) => panic!("the run ended before it ran: {run:?}"),
    }
}

/// Reads every line the way the host does, flushing when due, until the run is closed.
fn drive(active: &mut ActiveRun) -> Finish {
    loop {
        while let Some(line) = block_on(active.next_line()) {
            active.accept(&line);
            if active.flush_due() {
                block_on(active.flush()).expect("flush");
            }
        }
        match block_on(active.finish()).expect("finish") {
            Finish::Relaunched => {}
            done => return done,
        }
    }
}

fn run_to_end(rig: &Rig) -> Run {
    let task = claim(rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    match drive(&mut run) {
        Finish::Completed(run) => *run,
        other => panic!("not completed: {other:?}"),
    }
}

fn events_of(rig: &Rig, run: &RunId) -> Vec<RunEvent> {
    block_on(rig.harness.plane.run_events(run, 0, 1000)).expect("events")
}

fn ticket_status(rig: &Rig, key: &str) -> TicketStatus {
    block_on(rig.harness.plane.ticket(&key.parse().expect("key")))
        .expect("ticket")
        .status
}

#[test]
fn a_launch_names_the_workspace_agent_and_project_that_own_the_run() {
    let rig = rig(Harness::new(), vec![Script::ok(&["session:s-1"])]);
    post(&rig, "hello", None);
    let _ = run_to_end(&rig);
    let owners = rig.launcher.owners();
    assert_eq!(owners.len(), 1);
    assert_eq!(owners[0].workspace, "default");
    assert_eq!(owners[0].project, "fogon");
    assert_ne!(owners[0].agent, "");
    assert_eq!(owners[0].before_start, None);
}

#[test]
fn a_successful_turn_stores_its_events_in_order_and_sends_the_ticket_to_review() {
    let rig = rig(
        Harness::new(),
        vec![Script::ok(&[
            "session:s-1",
            "text:working",
            "usage:42",
            "text:done",
        ])],
    );
    post(&rig, "fix it", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(run.session_out.as_deref(), Some("s-1"));
    assert_eq!(run.usage.input_tokens, 42);
    let events = events_of(&rig, &run.id);
    let seen: Vec<(u64, EventKind, &str)> = events
        .iter()
        .map(|e| (e.seq, e.kind, e.payload.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![
            (1, EventKind::Session, "s-1"),
            (2, EventKind::Text, "working"),
            (3, EventKind::Usage, "42"),
            (4, EventKind::Text, "done"),
        ]
    );
    assert_eq!(ticket_status(&rig, "FOGO-1"), TicketStatus::InReview);
    let ticket = block_on(rig.harness.plane.ticket(&"FOGO-1".parse().unwrap())).unwrap();
    assert_eq!(ticket.result.expect("a result").summary, "done");
}

#[test]
fn the_second_turn_resumes_the_session_of_the_first() {
    let rig = rig(
        Harness::new(),
        vec![
            Script::ok(&["session:s-1", "text:one"]),
            Script::ok(&["session:s-1", "text:two"]),
        ],
    );
    post(&rig, "first", None);
    run_to_end(&rig);
    post(&rig, "second", Some("FOGO-1"));
    run_to_end(&rig);
    let launched = rig.launcher.launched();
    assert!(launched[0].args.is_empty(), "the first turn starts fresh");
    assert_eq!(launched[1].args, vec!["--resume", "s-1"]);
    assert_eq!(launched[1].stdin.as_deref(), Some("second"));
}

#[test]
fn a_missing_session_relaunches_without_resume_and_pins_the_new_one() {
    let rig = rig(
        Harness::new(),
        vec![
            Script::ok(&["session:old", "text:one"]),
            Script {
                lines: vec![
                    "resume_missing".to_owned(),
                    "error:no conversation".to_owned(),
                ],
                exit: 1,
                stderr: String::new(),
            },
            Script::ok(&["session:new", "text:again"]),
        ],
    );
    post(&rig, "first", None);
    run_to_end(&rig);
    post(&rig, "second", Some("FOGO-1"));
    let run = run_to_end(&rig);
    let launched = rig.launcher.launched();
    assert_eq!(launched[1].args, vec!["--resume", "old"]);
    assert!(launched[2].args.is_empty(), "the relaunch has no --resume");
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(run.session_out.as_deref(), Some("new"));
    let ticket = block_on(rig.harness.plane.ticket(&"FOGO-1".parse().unwrap())).unwrap();
    assert_eq!(ticket.session.expect("session").id, "new");
}

#[test]
fn a_failed_agent_blocks_the_ticket_with_its_reason() {
    let rig = rig(
        Harness::new(),
        vec![Script {
            lines: vec!["session:s".to_owned()],
            exit: 3,
            stderr: "boom".to_owned(),
        }],
    );
    post(&rig, "x", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Failed);
    let failure = run.failure.expect("failure");
    assert_eq!(
        (failure.code.as_str(), failure.text.as_str()),
        ("agent_failed", "boom")
    );
    assert_eq!(ticket_status(&rig, "FOGO-1"), TicketStatus::Blocked);
}

#[test]
fn a_workspace_that_cannot_be_made_fails_the_run_and_launches_nothing() {
    let harness = Harness::new();
    let link = local_link(&harness);
    let rig = rig_with(harness, vec![], link, Some("no disk"));
    post(&rig, "x", None);
    let task = claim(&rig);
    let Begun::Ended(run) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the run should have ended");
    };
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.failure.expect("failure").code, "workspace_failed");
    assert_eq!(rig.launcher.launched().len(), 0);
}

#[test]
fn a_launch_that_fails_fails_the_run() {
    let rig = rig(Harness::new(), vec![]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let Begun::Ended(run) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the run should have ended");
    };
    assert_eq!(run.failure.expect("failure").code, "launch_failed");
}

#[test]
fn events_go_out_at_64_or_after_a_second_never_before() {
    let rig = rig(Harness::new(), vec![Script::ok(&[])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    assert!(!run.flush_due(), "nothing buffered");
    run.accept("text:one");
    assert!(!run.flush_due(), "one event, no time passed");
    rig.harness.clock.advance(1_000);
    assert!(run.flush_due(), "its oldest event is a second old");
    block_on(run.flush()).expect("flush");
    assert!(!run.flush_due());
    for i in 0..63 {
        run.accept(&format!("text:{i}"));
    }
    assert!(!run.flush_due(), "63 events and no time");
    run.accept("text:64th");
    assert!(run.flush_due(), "64 events");
}

/// A link that holds back the first event of the first batch it is given, so the control plane
/// answers a gap.
struct GapLink {
    inner: Arc<dyn RuntimeLink>,
    dropped: AtomicBool,
}

#[async_trait]
impl RuntimeLink for GapLink {
    async fn claim(&self, r: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        self.inner.claim(r).await
    }
    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
        self.inner.heartbeat().await
    }
    async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
        self.inner.start(run).await
    }
    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
        if !self.dropped.swap(true, Ordering::SeqCst) {
            return self.inner.events(run, &batch[1..]).await;
        }
        self.inner.events(run, batch).await
    }
    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
        self.inner.tool(run, call).await
    }
    async fn complete(&self, run: &RunId, c: Completion) -> Result<Run, WorkError> {
        self.inner.complete(run, c).await
    }
}

#[test]
fn a_gap_resends_from_the_seq_the_control_plane_expects() {
    let harness = Harness::new();
    let link: Arc<dyn RuntimeLink> = Arc::new(GapLink {
        inner: local_link(&harness),
        dropped: AtomicBool::new(false),
    });
    let rig = rig_with(
        harness,
        vec![Script::ok(&["text:a", "text:b", "text:c"])],
        link,
        None,
    );
    post(&rig, "x", None);
    let run = run_to_end(&rig);
    let seqs: Vec<u64> = events_of(&rig, &run.id).iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![1, 2, 3], "nothing lost, nothing out of order");
}

/// A link that stores the first batch and then insists the control plane expects seq 1.
struct ForgetfulLink {
    inner: Arc<dyn RuntimeLink>,
    calls: std::sync::atomic::AtomicU32,
}

#[async_trait]
impl RuntimeLink for ForgetfulLink {
    async fn claim(&self, r: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        self.inner.claim(r).await
    }
    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
        self.inner.heartbeat().await
    }
    async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
        self.inner.start(run).await
    }
    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return self.inner.events(run, batch).await;
        }
        Err(WorkError::Domain(DomainError::SeqGap { expected_seq: 1 }))
    }
    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
        self.inner.tool(run, call).await
    }
    async fn complete(&self, run: &RunId, c: Completion) -> Result<Run, WorkError> {
        self.inner.complete(run, c).await
    }
}

#[test]
fn a_gap_the_buffer_cannot_fill_is_an_error() {
    let harness = Harness::new();
    let link: Arc<dyn RuntimeLink> = Arc::new(ForgetfulLink {
        inner: local_link(&harness),
        calls: std::sync::atomic::AtomicU32::new(0),
    });
    let rig = rig_with(harness, vec![Script::ok(&[])], link, None);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    run.accept("text:a");
    run.accept("text:b");
    block_on(run.flush()).expect("the first batch is stored and forgotten");
    run.accept("text:c");
    let error = block_on(run.flush()).expect_err("seq 1 is gone from the buffer");
    assert!(matches!(error, WorkError::Conflict(_)), "{error:?}");
}

#[test]
fn a_cancel_in_a_heartbeat_stops_the_agent_with_the_grace_and_ends_the_run_cancelled() {
    let rig = rig(Harness::new(), vec![Script::ok(&["text:a", "text:b"])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    block_on(rig.harness.plane.cancel_ticket(&"FOGO-1".parse().unwrap())).expect("cancel");
    let reply = block_on(rig.link.heartbeat()).expect("heartbeat");
    let signal = run.apply_heartbeat(&reply);
    assert_eq!(signal, Signal::Stop(StopReason::Cancelled));
    block_on(run.abort(signal).expect("an abort").run());
    assert_eq!(rig.launcher.terminations(), vec![Duration::from_secs(10)]);
    let Finish::Completed(closed) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(closed.status, RunStatus::Cancelled);
    assert_eq!(ticket_status(&rig, "FOGO-1"), TicketStatus::Cancelled);
}

#[test]
fn a_cancel_in_the_events_reply_stops_the_run_too() {
    let rig = rig(Harness::new(), vec![Script::ok(&[])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    block_on(rig.harness.plane.cancel_ticket(&"FOGO-1".parse().unwrap())).expect("cancel");
    run.accept("text:a");
    assert_eq!(
        block_on(run.flush()).expect("flush"),
        Signal::Stop(StopReason::Cancelled)
    );
}

#[test]
fn a_lost_lease_kills_the_agent_at_once_and_reports_nothing() {
    let rig = rig(Harness::new(), vec![Script::ok(&["text:a"])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    rig.harness.clock.advance(10 * 60_000);
    block_on(rig.harness.plane.sweep_leases()).expect("sweep");
    run.accept("text:late");
    assert_eq!(block_on(run.flush()).expect("flush"), Signal::LeaseLost);
    block_on(run.abort(Signal::LeaseLost).expect("an abort").run());
    assert_eq!(rig.launcher.terminations(), vec![Duration::ZERO]);
    assert!(matches!(
        block_on(run.finish()).expect("finish"),
        Finish::LeaseLost
    ));
    let stored = block_on(rig.harness.plane.run(&run.run_id().clone())).expect("run");
    assert_eq!(
        stored.status,
        RunStatus::Lost,
        "the orchestrator's verdict stands"
    );
}

#[test]
fn a_run_is_cut_at_120_percent_of_its_tokens() {
    let rig = rig(
        Harness::new(),
        vec![Script::ok(&["usage:1200", "usage:1201"])],
    );
    post(&rig, "x", None);
    let mut task = claim(&rig);
    task.prompt.max_tokens = Some(1_000);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    assert_eq!(
        run.check_limit(),
        Signal::Continue,
        "exactly 120% is still inside"
    );
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    let signal = run.check_limit();
    assert_eq!(signal, Signal::Stop(StopReason::TokenLimit));
    block_on(run.abort(signal).expect("an abort").run());
    let Finish::Completed(closed) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    let failure = closed.failure.expect("failure");
    assert_eq!(failure.code, "limit_exceeded");
    assert!(failure.text.contains("tokens"), "{}", failure.text);
}

#[test]
fn a_run_without_a_token_limit_is_never_cut_for_tokens() {
    let rig = rig(Harness::new(), vec![Script::ok(&["usage:999999999"])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    assert_eq!(run.check_limit(), Signal::Continue);
}

#[test]
fn a_run_is_cut_at_120_percent_of_its_minutes() {
    let harness = Harness::with_profile(|profile| profile.limits_minutes = Some(10));
    let rig = rig(harness, vec![Script::ok(&["text:a"])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    for _ in 0..48 {
        // Heartbeats keep the lease alive for the whole run.
        rig.harness.clock.advance(15_000);
        block_on(rig.link.heartbeat()).expect("heartbeat");
    }
    assert_eq!(
        run.check_limit(),
        Signal::Continue,
        "exactly 120% is still inside"
    );
    rig.harness.clock.advance(1);
    block_on(rig.link.heartbeat()).expect("heartbeat");
    let signal = run.check_limit();
    assert_eq!(signal, Signal::Stop(StopReason::Limit));
    block_on(run.abort(signal).expect("an abort").run());
    let Finish::Completed(closed) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    assert_eq!(closed.failure.expect("failure").code, "limit_exceeded");
}

/// Applies guardrails to the project of the harness, as an operator would.
fn guard_project(rig: &Rig, edit: impl FnOnce(&mut crate::work::domain::Guardrails)) {
    let mut project = block_on(rig.harness.plane.projects())
        .expect("projects")
        .remove(0);
    edit(&mut project.guardrails);
    block_on(rig.harness.plane.apply_project(project)).expect("apply");
}

#[test]
fn a_run_is_cut_at_120_percent_of_the_guardrail_minutes() {
    // The profile sets no limit (the 240 minute default); the project's guardrails do.
    let rig = rig(Harness::new(), vec![Script::ok(&["text:a"])]);
    guard_project(&rig, |g| g.limits.minutes = Some(10));
    post(&rig, "x", None);
    let task = claim(&rig);
    assert_eq!(task.run.max_minutes, 10);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    for _ in 0..48 {
        rig.harness.clock.advance(15_000);
        block_on(rig.link.heartbeat()).expect("heartbeat");
    }
    assert_eq!(
        run.check_limit(),
        Signal::Continue,
        "exactly 120% is still inside"
    );
    rig.harness.clock.advance(1);
    block_on(rig.link.heartbeat()).expect("heartbeat");
    let signal = run.check_limit();
    assert_eq!(signal, Signal::Stop(StopReason::Limit));
    block_on(run.abort(signal).expect("an abort").run());
    let Finish::Completed(closed) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    assert_eq!(closed.failure.expect("failure").code, "limit_exceeded");
}

#[test]
fn a_turn_is_cut_when_it_passes_what_is_left_of_the_conversation_budget() {
    let rig = rig(
        Harness::new(),
        vec![Script::ok(&["usage:500", "usage:501"])],
    );
    let mut agent = block_on(rig.harness.plane.agent(
        &WorkspaceName::default(),
        &AgentName::new("fogon-agent").expect("agent"),
    ))
    .expect("agent")
    .expect("the default agent");
    agent.talk_settings.budget_tokens = Some(500);
    block_on(rig.harness.plane.put_agent(agent)).expect("put");
    let conversation = block_on(rig.harness.plane.open_conversation(
        &WorkspaceName::default(),
        OpenConversation {
            agent: AgentName::new("fogon-agent").expect("agent"),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .expect("open");
    block_on(rig.harness.plane.post_conversation_message(
        &WorkspaceName::default(),
        &conversation.id,
        "hello",
    ))
    .expect("post");
    let task = claim(&rig);
    assert!(task.run.is_turn());
    assert_eq!(task.prompt.budget_tokens, Some(500));
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    assert_eq!(
        run.check_limit(),
        Signal::Continue,
        "exactly the budget is still inside"
    );
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    let signal = run.check_limit();
    assert_eq!(signal, Signal::Stop(StopReason::BudgetExhausted));
    block_on(run.abort(signal).expect("an abort").run());
    let Finish::Completed(closed) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    assert_eq!(closed.failure.expect("failure").code, "budget_exhausted");
    let thread = block_on(rig.harness.plane.conversation_messages_in(
        &WorkspaceName::default(),
        &conversation.id,
        0,
        10,
    ))
    .expect("thread");
    let last = thread.last().expect("a line");
    assert_eq!(last.author, Author::Agent);
    assert!(last.text.contains("token budget"), "{}", last.text);
}

#[test]
fn a_run_is_cut_at_120_percent_of_the_guardrail_tokens() {
    // No profile token limit and no prompt source: the guardrails alone put the ceiling.
    let rig = rig(
        Harness::new(),
        vec![Script::ok(&["usage:1200", "usage:1201"])],
    );
    guard_project(&rig, |g| g.limits.tokens = Some(1_000));
    post(&rig, "x", None);
    let task = claim(&rig);
    assert_eq!(task.prompt.max_tokens, Some(1_000));
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    assert_eq!(run.check_limit(), Signal::Continue);
    let line = block_on(run.next_line()).expect("a line");
    run.accept(&line);
    let signal = run.check_limit();
    assert_eq!(signal, Signal::Stop(StopReason::TokenLimit));
    block_on(run.abort(signal).expect("an abort").run());
    let Finish::Completed(closed) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    assert_eq!(closed.failure.expect("failure").code, "limit_exceeded");
}

#[test]
fn a_flush_error_keeps_the_events_for_the_next_try() {
    struct Down(Arc<dyn RuntimeLink>, AtomicBool);
    #[async_trait]
    impl RuntimeLink for Down {
        async fn claim(&self, r: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
            self.0.claim(r).await
        }
        async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
            self.0.heartbeat().await
        }
        async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
            self.0.start(run).await
        }
        async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
            if self.1.load(Ordering::SeqCst) {
                return Err(WorkError::Unavailable("down".to_owned()));
            }
            self.0.events(run, batch).await
        }
        async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
            self.0.tool(run, call).await
        }
        async fn complete(&self, run: &RunId, c: Completion) -> Result<Run, WorkError> {
            self.0.complete(run, c).await
        }
    }
    let harness = Harness::new();
    let down = Arc::new(Down(local_link(&harness), AtomicBool::new(true)));
    let rig = rig_with(harness, vec![Script::ok(&[])], down.clone(), None);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    run.accept("text:a");
    run.accept("text:b");
    assert!(block_on(run.flush()).is_err());
    down.1.store(false, Ordering::SeqCst);
    assert_eq!(block_on(run.flush()).expect("flush"), Signal::Continue);
    let seqs: Vec<u64> = events_of(&rig, run.run_id())
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(seqs, vec![1, 2]);
}

#[test]
fn events_that_no_longer_fit_stop_the_run() {
    let rig = rig(Harness::new(), vec![Script::ok(&[])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let mut last = Signal::Continue;
    for _ in 0..=ExecutorConfig::default().max_buffered {
        last = run.accept("text:a");
    }
    assert_eq!(last, Signal::Stop(StopReason::EventsLost));
}

#[test]
fn a_run_for_another_provider_is_refused_without_launching() {
    let harness = Harness::with_profile(|profile| profile.provider = "codex".to_owned());
    let link = local_link(&harness);
    let rig = rig_with(harness, vec![Script::ok(&[])], link, None);
    post(&rig, "x", None);
    let task = block_on(rig.link.claim(&ClaimRequest {
        runtime: "local".to_owned(),
        free_slots: 1,
        providers: vec!["codex".to_owned()],
        labels: vec![],
        talk: true,
    }))
    .unwrap()
    .unwrap();
    let Begun::Ended(run) = block_on(rig.executor.begin(task)).unwrap() else {
        panic!("should end");
    };
    assert_eq!(run.failure.unwrap().code, "provider_mismatch");
    assert_eq!(rig.launcher.launched().len(), 0);
}

#[test]
fn the_local_link_hides_runs_of_other_runtimes() {
    let rig = rig(Harness::new(), vec![Script::ok(&[])]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let other = LocalLink::new(rig.harness.plane.clone(), "other", Arc::new(NoopQueueWaker));
    let error = block_on(other.start(&task.run.id)).expect_err("not held");
    assert!(matches!(error, WorkError::LeaseLost { .. }));
    let error = block_on(other.tool(
        &task.run.id,
        &ToolCall {
            tool: "get_ticket".to_owned(),
            arguments: "{}".to_owned(),
        },
    ))
    .expect_err("not held");
    assert!(matches!(error, WorkError::LeaseLost { .. }));
    let _ = DomainError::EmptyMessage;
}

/// A gateway that remembers which runs have an open secret.
#[derive(Default)]
struct RecordingGateway {
    open: std::sync::Mutex<Vec<String>>,
    ever: std::sync::Mutex<Vec<String>>,
}

impl ToolGateway for RecordingGateway {
    fn open(&self, run: &RunId) -> ToolAccess {
        self.open.lock().unwrap().push(run.to_string());
        self.ever.lock().unwrap().push(run.to_string());
        ToolAccess {
            url: "http://127.0.0.1:1".to_owned(),
            secret: "s3cret".to_owned(),
        }
    }

    fn revoke(&self, run: &RunId) {
        self.open
            .lock()
            .unwrap()
            .retain(|id| *id != run.to_string());
    }
}

#[test]
fn the_secret_of_a_run_lives_exactly_as_long_as_the_run() {
    let harness = Harness::new();
    let gateway = Arc::new(RecordingGateway::default());
    let link = local_link(&harness);
    let launcher = Arc::new(ScriptedLauncher::new(vec![Script::ok(&["text:hi"])]));
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher,
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: None,
            }),
            clock: harness.clock.clone(),
            gateway: Some(gateway.clone()),
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher: Arc::new(ScriptedLauncher::default()),
        link,
    };
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    assert_eq!(gateway.open.lock().unwrap().len(), 1, "open while it runs");
    let Finish::Completed(_) = drive(&mut run) else {
        panic!("not completed");
    };
    assert_eq!(gateway.open.lock().unwrap().len(), 1, "open until dropped");
    drop(run);
    assert!(
        gateway.open.lock().unwrap().is_empty(),
        "revoked with the run"
    );
    assert_eq!(gateway.ever.lock().unwrap().len(), 1);
}

#[test]
fn a_run_that_never_launched_leaves_no_secret_behind() {
    let harness = Harness::new();
    let gateway = Arc::new(RecordingGateway::default());
    let link = local_link(&harness);
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: Arc::new(ScriptedLauncher::new(vec![])),
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: None,
            }),
            clock: harness.clock.clone(),
            gateway: Some(gateway.clone()),
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher: Arc::new(ScriptedLauncher::default()),
        link,
    };
    post(&rig, "x", None);
    let task = claim(&rig);
    let Begun::Ended(closed) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the launch has no script: the run must fail");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    assert!(gateway.open.lock().unwrap().is_empty());
}

struct Echo;

#[async_trait]
impl crate::work::application::ToolHost for Echo {
    async fn call(&self, run: &Run, call: &ToolCall) -> ToolReply {
        ToolReply {
            content: format!("{}:{}:{}", run.id, call.tool, call.arguments),
            is_error: false,
        }
    }
}

#[test]
fn a_local_tool_call_reaches_the_tool_host_only_for_a_run_the_runtime_holds() {
    let harness = Harness::new();
    let waker = Arc::new(NoopQueueWaker);
    let link =
        LocalLink::new(harness.plane.clone(), "local", waker.clone()).with_tools(Arc::new(Echo));
    let rig = rig_with(harness, vec![Script::ok(&[])], Arc::new(link.clone()), None);
    post(&rig, "x", None);
    let task = claim(&rig);
    let call = ToolCall {
        tool: "get_ticket".to_owned(),
        arguments: "{}".to_owned(),
    };
    let reply = block_on(link.tool(&task.run.id, &call)).expect("a reply");
    assert_eq!(reply.content, format!("{}:get_ticket:{{}}", task.run.id));
    // Another runtime's link does not hold the run.
    let stranger =
        LocalLink::new(rig.harness.plane.clone(), "other", waker).with_tools(Arc::new(Echo));
    assert!(matches!(
        block_on(stranger.tool(&task.run.id, &call)),
        Err(WorkError::LeaseLost { .. })
    ));
}

#[test]
fn a_local_link_without_tools_answers_an_error_the_agent_can_read() {
    let harness = Harness::new();
    let link = LocalLink::new(harness.plane.clone(), "local", Arc::new(NoopQueueWaker));
    let rig = rig_with(harness, vec![Script::ok(&[])], Arc::new(link.clone()), None);
    post(&rig, "x", None);
    let task = claim(&rig);
    let reply = block_on(link.tool(
        &task.run.id,
        &ToolCall {
            tool: "get_ticket".to_owned(),
            arguments: "{}".to_owned(),
        },
    ))
    .expect("a reply");
    assert!(reply.is_error);
}

/// A link whose `start` fails for a reason that is neither a lease loss nor a retried conflict.
struct StartFailsLink {
    inner: Arc<dyn RuntimeLink>,
}

#[async_trait]
impl RuntimeLink for StartFailsLink {
    async fn claim(&self, r: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        self.inner.claim(r).await
    }
    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
        self.inner.heartbeat().await
    }
    async fn start(&self, _run: &RunId) -> Result<Run, WorkError> {
        Err(WorkError::Corrupt(
            "a row the schema does not know".to_owned(),
        ))
    }
    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
        self.inner.events(run, batch).await
    }
    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
        self.inner.tool(run, call).await
    }
    async fn complete(&self, run: &RunId, c: Completion) -> Result<Run, WorkError> {
        self.inner.complete(run, c).await
    }
}

#[test]
fn a_start_that_fails_ends_the_run_failed_instead_of_leaving_it_claimed() {
    let harness = Harness::new();
    let link: Arc<dyn RuntimeLink> = Arc::new(StartFailsLink {
        inner: local_link(&harness),
    });
    let rig = rig_with(harness, vec![Script::ok(&["text:hi"])], link, None);
    post(&rig, "x", None);
    let task = claim(&rig);
    let run_id = task.run.id.clone();
    let Begun::Ended(closed) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the run must end failed, not stay claimed");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    assert_eq!(closed.failure.expect("failure").code, "start_failed");
    assert_eq!(
        rig.launcher.terminations(),
        vec![Duration::ZERO],
        "agent stopped"
    );
    let stored = block_on(rig.harness.plane.run(&run_id)).expect("run");
    assert_eq!(
        stored.status,
        RunStatus::Failed,
        "no claim left until the lease expires"
    );
}

/// The run's secret never leaves the runtime in an event, a result or a failure text, even when
/// the agent prints it.
#[test]
fn an_agent_that_prints_the_run_secret_produces_events_without_it() {
    let harness = Harness::new();
    let gateway = Arc::new(RecordingGateway::default());
    let link = local_link(&harness);
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: Arc::new(ScriptedLauncher::new(vec![Script {
                lines: vec![
                    "text:the key is s3cret, really".to_owned(),
                    "error:boom s3cret".to_owned(),
                ],
                exit: 1,
                stderr: "stderr s3cret".to_owned(),
            }])),
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: None,
            }),
            clock: harness.clock.clone(),
            gateway: Some(gateway),
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher: Arc::new(ScriptedLauncher::default()),
        link,
    };
    post(&rig, "x", None);
    let task = claim(&rig);
    let mut run = active(block_on(rig.executor.begin(task)).expect("begin"));
    let Finish::Completed(done) = drive(&mut run) else {
        panic!("not completed");
    };
    let events = events_of(&rig, &done.id);
    assert_eq!(events.len(), 1);
    let everything = format!("{events:?}{done:?}");
    assert!(!everything.contains("s3cret"), "{everything}");
    assert!(
        everything.contains("the key is"),
        "the rest of the text stays"
    );
}

/// A workspace that remembers what the executor asked it to prepare.
struct RecordingWorkspace {
    seen: std::sync::Mutex<Vec<(String, Option<String>, String)>>,
}

#[async_trait]
impl Workspace for RecordingWorkspace {
    async fn prepare(
        &self,
        project: &str,
        ticket: &TicketKey,
    ) -> Result<std::path::PathBuf, WorkspaceError> {
        self.prepare_for(project, None, ticket).await
    }

    async fn prepare_for(
        &self,
        project: &str,
        agent: Option<&crate::work::domain::AgentName>,
        ticket: &TicketKey,
    ) -> Result<std::path::PathBuf, WorkspaceError> {
        self.seen.lock().unwrap().push((
            project.to_owned(),
            agent.map(ToString::to_string),
            ticket.to_string(),
        ));
        Ok(workdir_for(
            std::path::Path::new("/runtime"),
            project,
            agent,
            ticket,
        ))
    }
}

#[test]
fn a_run_prepares_the_directory_of_the_agent_of_its_ticket() {
    let harness = Harness::new();
    let link = local_link(&harness);
    let workspace = Arc::new(RecordingWorkspace {
        seen: std::sync::Mutex::new(Vec::new()),
    });
    let launcher = Arc::new(ScriptedLauncher::new(vec![Script::ok(&["session:s1"])]));
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher,
            driver: Arc::new(StubDriver),
            workspace: workspace.clone(),
            clock: harness.clock.clone(),
            gateway: None,
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher: Arc::new(ScriptedLauncher::new(vec![])),
        link,
    };
    post(&rig, "work", None);
    let task = claim(&rig);
    drop(block_on(rig.executor.begin(task)).expect("begin"));
    assert_eq!(
        *workspace.seen.lock().unwrap(),
        [(
            "fogon".to_owned(),
            Some("fogon-agent".to_owned()),
            "FOGO-1".to_owned()
        )]
    );
}

#[test]
fn two_agents_on_the_same_ticket_key_never_share_a_directory() {
    use crate::work::domain::AgentName;
    let root = std::path::Path::new("/runtime");
    let key: TicketKey = "FOGO-1".parse().expect("key");
    let a = AgentName::new("alpha").expect("name");
    let b = AgentName::new("beta").expect("name");
    let first = workdir_for(root, "fogon", Some(&a), &key);
    let second = workdir_for(root, "fogon", Some(&b), &key);
    assert_eq!(
        first,
        std::path::Path::new("/runtime/work/fogon/alpha/FOGO-1")
    );
    assert_ne!(first, second);
    // Another project keeps its own tree, and a ticket with no agent keeps the old layout.
    assert_ne!(first, workdir_for(root, "shop", Some(&a), &key));
    assert_eq!(
        workdir_for(root, "fogon", None, &key),
        workdir(root, "fogon", &key)
    );
    assert!(
        first.starts_with(root.join("work")),
        "under the runtime's own root"
    );
}

// ---- secrets (S6, D143)

mod secrets {
    use super::*;
    use crate::work::domain::{RunSecret, SecretName, SecretScope};

    /// A link that gives the run these secrets and otherwise is the local one.
    struct SecretLink {
        inner: Arc<dyn RuntimeLink>,
        secrets: Vec<RunSecret>,
    }

    #[async_trait]
    impl RuntimeLink for SecretLink {
        async fn claim(&self, request: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
            self.inner.claim(request).await
        }
        async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
            self.inner.heartbeat().await
        }
        async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
            self.inner.start(run).await
        }
        async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
            self.inner.events(run, batch).await
        }
        async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
            self.inner.tool(run, call).await
        }
        async fn secrets(&self, _run: &RunId) -> Result<Vec<RunSecret>, WorkError> {
            Ok(self.secrets.clone())
        }
        async fn complete(&self, run: &RunId, c: Completion) -> Result<Run, WorkError> {
            self.inner.complete(run, c).await
        }
    }

    /// Opens `enc:<plain>` and refuses anything else.
    struct Opener;

    impl SecretOpener for Opener {
        fn open(&self, ciphertext: &str) -> Result<String, String> {
            ciphertext
                .strip_prefix("enc:")
                .map(str::to_owned)
                .ok_or_else(|| "not for this key".to_owned())
        }
    }

    fn secret(name: &str, ciphertext: Option<&str>) -> RunSecret {
        RunSecret {
            scope: SecretScope::Project("fogon".to_owned()),
            name: SecretName::new(name).expect("name"),
            ciphertext: ciphertext.map(str::to_owned),
        }
    }

    fn secret_rig(secrets: Vec<RunSecret>, opener: bool, script: Script) -> Rig {
        let harness = Harness::new();
        let link: Arc<dyn RuntimeLink> = Arc::new(SecretLink {
            inner: local_link(&harness),
            secrets,
        });
        let mut rig = rig_with(harness, vec![script], link, None);
        rig.executor = rig
            .executor
            .with_secrets(opener.then(|| Arc::new(Opener) as Arc<dyn SecretOpener>));
        rig
    }

    fn ended(rig: &Rig) -> Run {
        post(rig, "work", None);
        let task = claim(rig);
        let Begun::Ended(run) = block_on(rig.executor.begin(task)).expect("begin") else {
            panic!("the run should have ended");
        };
        *run
    }

    #[test]
    fn a_secret_reaches_the_run_in_its_environment_and_nowhere_else() {
        let rig = secret_rig(
            vec![secret("API_KEY", Some("enc:hunter2-value"))],
            true,
            Script::ok(&["text:done"]),
        );
        post(&rig, "use the key", None);
        let _ = run_to_end(&rig);
        let launched = rig.launcher.launched();
        assert_eq!(launched.len(), 1);
        let invocation = &launched[0];
        assert_eq!(
            invocation.env.get("API_KEY").map(String::as_str),
            Some("hunter2-value")
        );
        assert!(invocation.args.iter().all(|arg| !arg.contains("hunter2")));
        assert!(
            !invocation
                .stdin
                .as_deref()
                .unwrap_or_default()
                .contains("hunter2")
        );
        assert!(
            invocation
                .files
                .iter()
                .all(|f| !f.content.contains("hunter2"))
        );
        assert!(!format!("{invocation:?}").contains("hunter2"));
    }

    #[test]
    fn the_run_gets_the_names_of_its_secrets_and_never_their_values() {
        let rig = secret_rig(
            vec![
                secret("API_KEY", Some("enc:hunter2-value")),
                secret("DB_PASSWORD", Some("enc:another-value")),
            ],
            true,
            Script::ok(&["text:done"]),
        );
        post(&rig, "use the key", None);
        let _ = run_to_end(&rig);
        let launched = rig.launcher.launched();
        assert_eq!(
            launched[0]
                .env
                .get("FOGON_SECRET_NAMES")
                .map(String::as_str),
            Some("API_KEY,DB_PASSWORD")
        );
    }

    #[test]
    fn a_run_without_secrets_gets_no_list_of_names() {
        let rig = secret_rig(vec![], true, Script::ok(&["text:done"]));
        post(&rig, "work", None);
        let _ = run_to_end(&rig);
        assert!(
            !rig.launcher.launched()[0]
                .env
                .contains_key("FOGON_SECRET_NAMES")
        );
    }

    #[test]
    fn a_secret_an_agent_sends_through_its_tools_is_redacted_before_it_leaves_the_runtime() {
        let harness = Harness::new();
        let local = LocalLink::new(harness.plane.clone(), "local", Arc::new(NoopQueueWaker))
            .with_tools(Arc::new(Echo));
        let link: Arc<dyn RuntimeLink> = Arc::new(SecretLink {
            inner: Arc::new(local),
            secrets: vec![secret("API_KEY", Some("enc:hunter2-value"))],
        });
        let in_flight = InFlightSecrets::default();
        // The gateway calls through this one.
        let gateway_link = RedactingLink::new(link.clone(), in_flight.clone());
        let mut rig = rig_with(harness, vec![Script::ok(&["text:done"])], link, None);
        rig.executor = rig
            .executor
            .with_secrets(Some(Arc::new(Opener) as Arc<dyn SecretOpener>))
            .with_in_flight(in_flight.clone());
        post(&rig, "use the key", None);
        let task = claim(&rig);
        let id = task.run.id.clone();
        let run = active(block_on(rig.executor.begin(task)).expect("begin"));
        let call = ToolCall {
            tool: "deliver_result".to_owned(),
            arguments: r#"{"summary":"the key is hunter2-value"}"#.to_owned(),
        };
        let reply = block_on(gateway_link.tool(&id, &call)).expect("a reply");
        assert!(!reply.content.contains("hunter2"), "{}", reply.content);
        assert!(
            reply.content.contains("[redacted:API_KEY]"),
            "{}",
            reply.content
        );
        // The run's hold ends with it.
        drop(run);
        assert_eq!(in_flight.len(), 0);
    }

    #[test]
    fn every_secret_value_is_redacted_from_the_events_and_the_result() {
        let rig = secret_rig(
            vec![secret("API_KEY", Some("enc:hunter2-value"))],
            true,
            Script::ok(&[
                "text:the key is hunter2-value, twice hunter2-value",
                "text:quoted \\\"hunter2-value\\\"",
            ]),
        );
        post(&rig, "echo it", None);
        let run = run_to_end(&rig);
        let events = events_of(&rig, &run.id);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0].payload,
            "the key is [redacted:API_KEY], twice [redacted:API_KEY]"
        );
        for event in &events {
            assert!(!event.payload.contains("hunter2"), "{}", event.payload);
        }
        let ticket = block_on(rig.harness.plane.ticket(&"FOGO-1".parse().unwrap())).unwrap();
        let summary = ticket.result.expect("a result").summary;
        assert!(!summary.contains("hunter2"), "{summary}");
        assert!(summary.contains("[redacted:API_KEY]"));
    }

    #[test]
    fn a_secret_not_encrypted_to_this_runtime_fails_the_run_naming_it_and_launches_nothing() {
        let rig = secret_rig(
            vec![
                secret("API_KEY", Some("enc:fine")),
                secret("DB_PASSWORD", None),
            ],
            true,
            Script::ok(&[]),
        );
        let run = ended(&rig);
        assert_eq!(run.status, RunStatus::Failed);
        let failure = run.failure.expect("failure");
        assert_eq!(failure.code, "secret_missing");
        assert!(failure.text.contains("DB_PASSWORD"), "{}", failure.text);
        assert!(
            failure.text.contains("local"),
            "names the runtime: {}",
            failure.text
        );
        assert!(
            !failure.text.contains("API_KEY"),
            "only the missing one: {}",
            failure.text
        );
        assert_eq!(rig.launcher.launched().len(), 0);
    }

    fn executor_with(rig: &Rig, launcher: Arc<ScriptedLauncher>) -> RunExecutor {
        RunExecutor::new(
            ExecutorPorts {
                link: rig.link.clone(),
                launcher,
                driver: Arc::new(StubDriver),
                workspace: Arc::new(StubWorkspace {
                    dir: "/work/fogon/FOGO-1".into(),
                    refuse: None,
                }),
                clock: rig.harness.clock.clone(),
                gateway: None,
            },
            ExecutorConfig::default(),
        )
        .with_secrets(Some(Arc::new(Opener) as Arc<dyn SecretOpener>))
    }

    fn declare(rig: &Rig, servers: Vec<McpServer>) {
        let project = block_on(rig.harness.plane.projects())
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let mut agent = block_on(
            rig.harness
                .plane
                .agent(&project.workspace, &project.default_agent.unwrap()),
        )
        .unwrap()
        .unwrap();
        agent.mcp_servers = servers;
        block_on(rig.harness.plane.put_agent(agent)).unwrap();
    }

    fn stdio(name: &str, secret: &str, install: Option<&str>) -> McpServer {
        McpServer {
            name: name.to_owned(),
            transport: McpTransport::Stdio {
                command: "npx".to_owned(),
                args: vec![],
                install: install.map(str::to_owned),
            },
            secrets: vec![SecretName::new(secret).unwrap()],
            tools: vec!["search".to_owned()],
        }
    }

    #[test]
    fn a_declared_server_whose_secret_the_run_does_not_hold_fails_the_run_naming_it() {
        let rig = secret_rig(
            vec![secret("API_KEY", Some("enc:fine"))],
            true,
            Script::ok(&[]),
        );
        declare(&rig, vec![stdio("acme", "ACME_TOKEN", None)]);
        let run = ended(&rig);
        assert_eq!(run.status, RunStatus::Failed);
        let failure = run.failure.expect("failure");
        assert_eq!(failure.code, "secret_missing");
        assert!(
            failure.text.contains("ACME_TOKEN") && failure.text.contains("acme"),
            "{}",
            failure.text
        );
        assert!(!failure.text.contains("API_KEY"), "{}", failure.text);
        assert_eq!(rig.launcher.launched().len(), 0);
    }

    #[test]
    fn a_declared_server_whose_secret_the_run_holds_runs_and_the_owner_carries_its_install() {
        let rig = secret_rig(
            vec![secret("ACME_TOKEN", Some("enc:tok"))],
            true,
            Script::ok(&["text:done"]),
        );
        declare(
            &rig,
            vec![stdio("acme", "ACME_TOKEN", Some("npm i -g acme"))],
        );
        post(&rig, "work", None);
        let _ = run_to_end(&rig);
        let owners = rig.launcher.owners();
        assert_eq!(
            owners[0].mcp_installs,
            vec![McpInstall {
                server: "acme".to_owned(),
                command: "npm i -g acme".to_owned()
            }]
        );
    }

    #[test]
    fn a_launcher_with_no_isolation_refuses_a_stdio_server() {
        let rig = secret_rig(
            vec![secret("ACME_TOKEN", Some("enc:tok"))],
            true,
            Script::ok(&["text:done"]),
        );
        let host = Arc::new(
            ScriptedLauncher::new(vec![Script::ok(&["text:done"])])
                .with_mcp_stdio(McpStdio::Refused),
        );
        let mut rig = rig;
        rig.executor = executor_with(&rig, host.clone());
        declare(&rig, vec![stdio("acme", "ACME_TOKEN", None)]);
        let run = ended(&rig);
        let failure = run.failure.expect("failure");
        assert_eq!(failure.code, "mcp_stdio_unsupported");
        assert!(failure.text.contains("acme"), "{}", failure.text);
        assert_eq!(host.launched().len(), 0);
    }

    #[test]
    fn a_launcher_that_cannot_install_refuses_a_server_with_an_install_command() {
        let rig = secret_rig(
            vec![secret("ACME_TOKEN", Some("enc:tok"))],
            true,
            Script::ok(&[]),
        );
        let docker = Arc::new(
            ScriptedLauncher::new(vec![Script::ok(&["text:done"])]).with_mcp_stdio(McpStdio::Run),
        );
        let mut rig = rig;
        rig.executor = executor_with(&rig, docker.clone());
        declare(
            &rig,
            vec![stdio("acme", "ACME_TOKEN", Some("npm i -g acme"))],
        );
        let run = ended(&rig);
        let failure = run.failure.expect("failure");
        assert_eq!(failure.code, "mcp_install_unsupported");
        assert!(failure.text.contains("acme"), "{}", failure.text);
        assert_eq!(docker.launched().len(), 0);
    }

    #[test]
    fn a_runtime_without_a_key_cannot_read_the_secrets_of_a_run() {
        let rig = secret_rig(
            vec![secret("API_KEY", Some("enc:x"))],
            false,
            Script::ok(&[]),
        );
        let run = ended(&rig);
        let failure = run.failure.expect("failure");
        assert_eq!(failure.code, "secret_key_missing");
        assert!(failure.text.contains("API_KEY"));
        assert_eq!(rig.launcher.launched().len(), 0);
    }

    #[test]
    fn a_ciphertext_the_key_cannot_open_fails_the_run_without_leaking_it() {
        let rig = secret_rig(
            vec![secret("API_KEY", Some("garbage"))],
            true,
            Script::ok(&[]),
        );
        let run = ended(&rig);
        let failure = run.failure.expect("failure");
        assert_eq!(failure.code, "secret_undecryptable");
        assert!(failure.text.contains("API_KEY") && failure.text.contains("local"));
        assert!(!failure.text.contains("garbage"));
        assert_eq!(rig.launcher.launched().len(), 0);
    }
}

// ---- before_start and before_done (S8, T4.2)

fn script_of(text: &str) -> Script {
    Script::ok(&[text])
}

fn failing(code: i32, output: &str) -> Script {
    Script {
        lines: vec![output.to_owned()],
        exit: code,
        stderr: String::new(),
    }
}

fn guard_scripts(rig: &Rig, start: &[&str], done: &[&str]) {
    guard_project(rig, |g| {
        g.before_start = start
            .iter()
            .map(|s| crate::work::domain::GuardScript::new(s).expect("script"))
            .collect();
        g.before_done = done
            .iter()
            .map(|s| crate::work::domain::GuardScript::new(s).expect("script"))
            .collect();
    });
}

#[test]
fn a_failing_before_start_fails_the_run_before_the_agent_launches_with_the_output() {
    let rig = rig(
        Harness::new(),
        vec![failing(3, "npm ERR! boom"), script_of("text:never")],
    );
    guard_scripts(&rig, &["make deps"], &[]);
    post(&rig, "hello", None);
    let task = claim(&rig);
    let Begun::Ended(closed) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the agent must not start");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    let failure = closed.failure.expect("failure");
    assert_eq!(failure.code, "before_start_failed");
    assert!(failure.text.contains("make deps"), "{}", failure.text);
    assert!(failure.text.contains("npm ERR! boom"), "{}", failure.text);
    assert!(failure.text.contains('3'), "{}", failure.text);
    let launched = rig.launcher.launched();
    assert_eq!(
        launched.len(),
        1,
        "only the script was launched, not the agent"
    );
    assert_eq!(launched[0].program, "sh");
    assert!(launched[0].args.iter().any(|a| a.contains("make deps")));
    assert_eq!(
        launched[0].cwd,
        std::path::PathBuf::from("/work/fogon/FOGO-1")
    );
    assert_eq!(
        rig.launcher.owners().len(),
        1,
        "it runs where the run's owner runs"
    );
}

#[test]
fn a_passing_before_start_runs_every_script_in_order_and_then_launches_the_agent() {
    let rig = rig(
        Harness::new(),
        vec![script_of("one"), script_of("two"), script_of("text:hi")],
    );
    guard_scripts(&rig, &["make deps", "make seed"], &[]);
    post(&rig, "hello", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Succeeded);
    let launched = rig.launcher.launched();
    assert_eq!(launched.len(), 3);
    assert!(launched[0].args.iter().any(|a| a.contains("make deps")));
    assert!(launched[1].args.iter().any(|a| a.contains("make seed")));
    assert_eq!(launched[2].program, "stub-agent");
}

#[test]
fn a_before_start_failure_never_shows_the_secret_of_the_run() {
    let harness = Harness::new();
    let gateway = Arc::new(RecordingGateway::default());
    let link = local_link(&harness);
    let launcher = Arc::new(ScriptedLauncher::new(vec![failing(
        1,
        "token s3cret leaked",
    )]));
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: launcher.clone(),
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: None,
            }),
            clock: harness.clock.clone(),
            gateway: Some(gateway.clone()),
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher,
        link,
    };
    guard_scripts(&rig, &["make deps"], &[]);
    post(&rig, "x", None);
    let task = claim(&rig);
    let Begun::Ended(closed) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the agent must not start");
    };
    let text = closed.failure.expect("failure").text;
    assert!(!text.contains("s3cret"), "{text}");
    assert!(text.contains("[redacted]"), "{text}");
    assert!(
        gateway.open.lock().unwrap().is_empty(),
        "the access is revoked"
    );
}

#[test]
fn a_run_without_guardrails_launches_only_the_agent() {
    let rig = rig(Harness::new(), vec![script_of("text:hi")]);
    post(&rig, "hello", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Succeeded);
    let launched = rig.launcher.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0].program, "stub-agent");
}

/// A gateway that plays what the `Stop` hook reports.
#[derive(Default)]
struct DoneGateway {
    required: std::sync::Mutex<Vec<String>>,
    state: std::sync::Mutex<Option<DoneState>>,
}

impl ToolGateway for DoneGateway {
    fn open(&self, _run: &RunId) -> ToolAccess {
        ToolAccess {
            url: "http://127.0.0.1:1".to_owned(),
            secret: "s3cret".to_owned(),
        }
    }

    fn revoke(&self, _run: &RunId) {}

    fn require_before_done(&self, run: &RunId) {
        self.required.lock().unwrap().push(run.to_string());
    }

    fn before_done(&self, _run: &RunId) -> DoneState {
        self.state
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(DoneState::Pending)
    }
}

fn done_rig(state: Option<DoneState>, with_gateway: bool) -> (Rig, Arc<DoneGateway>) {
    let harness = Harness::new();
    let gateway = Arc::new(DoneGateway::default());
    *gateway.state.lock().unwrap() = state;
    let link = local_link(&harness);
    let launcher = Arc::new(ScriptedLauncher::new(vec![script_of("text:all done")]));
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: launcher.clone(),
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: None,
            }),
            clock: harness.clock.clone(),
            gateway: with_gateway.then(|| gateway.clone() as Arc<dyn ToolGateway>),
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher,
        link,
    };
    (rig, gateway)
}

#[test]
fn a_run_whose_before_done_failed_ends_failed_with_the_output() {
    let (rig, gateway) = done_rig(Some(DoneState::Failed("2 tests failed".to_owned())), true);
    guard_scripts(&rig, &[], &["make check"]);
    post(&rig, "hello", None);
    let run = run_to_end(&rig);
    assert_eq!(
        gateway.required.lock().unwrap().len(),
        1,
        "required for the run"
    );
    assert_eq!(run.status, RunStatus::Failed);
    let failure = run.failure.expect("failure");
    assert_eq!(failure.code, "before_done_failed");
    assert!(failure.text.contains("2 tests failed"), "{}", failure.text);
    assert_eq!(ticket_status(&rig, "FOGO-1"), TicketStatus::Blocked);
}

#[test]
fn a_run_whose_stop_hook_never_reported_cannot_succeed() {
    let (rig, _gateway) = done_rig(None, true);
    guard_scripts(&rig, &[], &["make check"]);
    post(&rig, "hello", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.failure.expect("failure").code, "before_done_failed");
}

#[test]
fn a_run_whose_before_done_passed_succeeds() {
    let (rig, _gateway) = done_rig(Some(DoneState::Passed), true);
    guard_scripts(&rig, &[], &["make check"]);
    post(&rig, "hello", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Succeeded);
}

#[test]
fn before_done_scripts_without_a_gateway_refuse_the_run() {
    let (rig, _gateway) = done_rig(Some(DoneState::Passed), false);
    guard_scripts(&rig, &[], &["make check"]);
    post(&rig, "hello", None);
    let task = claim(&rig);
    let Begun::Ended(closed) = block_on(rig.executor.begin(task)).expect("begin") else {
        panic!("the agent must not start");
    };
    assert_eq!(closed.failure.expect("failure").code, "before_done_failed");
    assert_eq!(rig.launcher.launched().len(), 0);
}

#[test]
fn a_run_without_before_done_never_asks_the_gateway() {
    let (rig, gateway) = done_rig(Some(DoneState::Failed("x".to_owned())), true);
    post(&rig, "hello", None);
    let run = run_to_end(&rig);
    assert_eq!(run.status, RunStatus::Succeeded);
    assert!(gateway.required.lock().unwrap().is_empty());
}

// ---- the scripts before the agent are bounded, cancellable and lease-aware

/// A process that never speaks (a stand-in for `sleep 99999`): it ends only when stopped. The
/// double gives up after many polls so a missing watch fails the test instead of hanging it.
struct Hanging {
    polls: u32,
    stopped: Arc<AtomicBool>,
}

#[async_trait]
impl Process for Hanging {
    async fn next_line(&mut self) -> Option<String> {
        std::future::poll_fn(|cx| {
            self.polls += 1;
            if self.stopped.load(std::sync::atomic::Ordering::SeqCst) || self.polls > 50 {
                std::task::Poll::Ready(None)
            } else {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        })
        .await
    }

    async fn wait(&mut self) -> ProcessExit {
        ProcessExit {
            code: if self.stopped.load(std::sync::atomic::Ordering::SeqCst) {
                None
            } else {
                Some(0)
            },
            stderr_tail: String::new(),
        }
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(HangingCanceller(self.stopped.clone()))
    }
}

struct HangingCanceller(Arc<AtomicBool>);

#[async_trait]
impl Canceller for HangingCanceller {
    async fn terminate(&self, _grace: Duration) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[derive(Default)]
struct HangingLauncher {
    stopped: Arc<AtomicBool>,
    launches: std::sync::atomic::AtomicU32,
}

#[async_trait]
impl Launcher for HangingLauncher {
    async fn launch(&self, _invocation: &Invocation) -> Result<Box<dyn Process>, LaunchError> {
        self.launches
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Box::new(Hanging {
            polls: 0,
            stopped: self.stopped.clone(),
        }))
    }
}

/// A guard that interrupts at once with `with`, remembering the budget it was given.
struct Interrupts {
    with: StartInterrupt,
    seen: Arc<std::sync::Mutex<Vec<Duration>>>,
}

#[async_trait]
impl StartGuard for Interrupts {
    async fn interrupted(&mut self, within: Duration) -> StartInterrupt {
        self.seen.lock().unwrap().push(within);
        self.with
    }
}

fn hanging_rig() -> (Rig, Arc<HangingLauncher>) {
    let harness = Harness::new();
    let link = local_link(&harness);
    let launcher = Arc::new(HangingLauncher::default());
    let executor = RunExecutor::new(
        ExecutorPorts {
            link: link.clone(),
            launcher: launcher.clone(),
            driver: Arc::new(StubDriver),
            workspace: Arc::new(StubWorkspace {
                dir: "/work/fogon/FOGO-1".into(),
                refuse: None,
            }),
            clock: harness.clock.clone(),
            gateway: None,
        },
        ExecutorConfig::default(),
    );
    let rig = Rig {
        harness,
        executor,
        launcher: Arc::new(ScriptedLauncher::default()),
        link,
    };
    guard_scripts(&rig, &["sleep 99999"], &[]);
    post(&rig, "hello", None);
    (rig, launcher)
}

#[test]
fn a_before_start_that_hangs_fails_the_run_at_its_budget_and_kills_the_script() {
    let (rig, launcher) = hanging_rig();
    let task = claim(&rig);
    let minutes = task.run.max_minutes.min(MAX_BEFORE_START_MINUTES);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut guard = Interrupts {
        with: StartInterrupt::TimedOut,
        seen: seen.clone(),
    };
    let Begun::Ended(closed) =
        block_on(rig.executor.begin_watched(task, &mut guard)).expect("begin")
    else {
        panic!("the agent must not start");
    };
    assert_eq!(closed.status, RunStatus::Failed);
    let failure = closed.failure.expect("failure");
    assert_eq!(failure.code, "before_start_failed");
    assert!(failure.text.contains("timed out after"), "{}", failure.text);
    assert!(failure.text.contains("sleep 99999"), "{}", failure.text);
    assert!(
        launcher.stopped.load(Ordering::SeqCst),
        "the script was terminated"
    );
    assert_eq!(
        launcher.launches.load(Ordering::SeqCst),
        1,
        "no agent launched"
    );
    assert_eq!(
        seen.lock().unwrap()[0],
        Duration::from_secs(u64::from(minutes) * 60)
    );
    assert!(minutes <= MAX_BEFORE_START_MINUTES);
}

#[test]
fn a_cancel_during_before_start_closes_the_run_cancelled_and_kills_the_script() {
    let (rig, launcher) = hanging_rig();
    let task = claim(&rig);
    let mut guard = Interrupts {
        with: StartInterrupt::Cancelled,
        seen: Arc::default(),
    };
    let Begun::Ended(closed) =
        block_on(rig.executor.begin_watched(task, &mut guard)).expect("begin")
    else {
        panic!("the agent must not start");
    };
    assert_eq!(closed.status, RunStatus::Cancelled);
    assert!(launcher.stopped.load(Ordering::SeqCst));
}

#[test]
fn a_lost_lease_during_before_start_kills_the_script_and_reports_nothing() {
    let (rig, launcher) = hanging_rig();
    let task = claim(&rig);
    let mut guard = Interrupts {
        with: StartInterrupt::LeaseLost,
        seen: Arc::default(),
    };
    let result = block_on(rig.executor.begin_watched(task, &mut guard));
    assert!(matches!(result, Err(WorkError::LeaseLost { .. })));
    assert!(launcher.stopped.load(Ordering::SeqCst));
}

/// T5.2: a conversation turn runs in the directory `prepare_talk` gives, resumes the session the
/// first turn recorded and its reply lands in the thread; a ticket run next to it is unchanged.
#[test]
fn a_conversation_turn_runs_in_the_talk_directory_resumes_and_replies() {
    use crate::work::application::OpenConversation;
    use crate::work::domain::{AgentName, WorkspaceName};
    let rig = rig(
        Harness::new(),
        vec![
            Script::ok(&["session:s1", "text:It syncs."]),
            Script::ok(&["text:Again."]),
        ],
    );
    let ws = WorkspaceName::default();
    let conversation = block_on(rig.harness.plane.open_conversation(
        &ws,
        OpenConversation {
            agent: AgentName::new("fogon-agent").unwrap(),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .unwrap();
    for text in ["how does sync work?", "and failures?"] {
        block_on(
            rig.harness
                .plane
                .post_conversation_message(&ws, &conversation.id, text),
        )
        .unwrap();
        let run = run_to_end(&rig);
        assert!(run.is_turn());
        assert_eq!(run.status, RunStatus::Succeeded);
    }
    let launched = rig.launcher.launched();
    assert_eq!(launched[0].cwd, std::path::Path::new("/work/fogon/FOGO-1"));
    assert!(!launched[0].args.iter().any(|a| a == "--resume"));
    assert_eq!(
        launched[1].args,
        ["--resume", "s1"],
        "the second turn resumes"
    );
    assert_eq!(launched[1].stdin.as_deref(), Some("and failures?"));
    let thread = block_on(
        rig.harness
            .plane
            .conversation_messages_in(&ws, &conversation.id, 0, 50),
    )
    .unwrap();
    let agent: Vec<&str> = thread
        .iter()
        .filter(|m| m.author != crate::work::domain::Author::Human)
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(agent, ["It syncs.", "Again."]);
}

/// T5.2: a work run is as before: a ticket, its directory from `prepare_for`, no conversation.
#[test]
fn a_work_run_still_prepares_its_ticket_directory_and_is_not_a_turn() {
    let rig = rig(
        Harness::new(),
        vec![Script::ok(&["session:s1", "text:done"])],
    );
    post(&rig, "build it", None);
    let run = run_to_end(&rig);
    assert!(!run.is_turn());
    assert!(run.conversation.is_none());
    assert_eq!(
        rig.launcher.launched()[0].cwd,
        std::path::Path::new("/work/fogon/FOGO-1")
    );
}

/// S7, T3.6: the owner of a run carries the allowlist Fogón computed, and what the launcher
/// refused during the run reaches the run log once.
mod egress {
    use super::*;
    use crate::work::domain::{HostPattern, Repo};
    use crate::work::runtime::BlockedHost;

    fn configure(rig: &Rig, additions: &[&str], servers: Vec<McpServer>) {
        let mut project = block_on(rig.harness.plane.projects())
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        project.repos = vec![Repo {
            url: "https://github.com/acme/shop.git".to_owned(),
            home: true,
        }];
        let agent_name = project.default_agent.clone().unwrap();
        let workspace = project.workspace.clone();
        block_on(rig.harness.plane.apply_project(project)).unwrap();
        let mut agent = block_on(rig.harness.plane.agent(&workspace, &agent_name))
            .unwrap()
            .unwrap();
        agent.mcp_servers = servers;
        agent.guardrails.network.allow = additions
            .iter()
            .map(|host| HostPattern::new(host).unwrap())
            .collect();
        block_on(rig.harness.plane.put_agent(agent)).unwrap();
    }

    fn blocked(host: &str, count: u64) -> BlockedHost {
        BlockedHost {
            host: host.to_owned(),
            reason: "No matching allow rule (default deny)".to_owned(),
            count,
        }
    }

    #[test]
    fn the_owner_carries_the_provider_the_git_host_the_http_servers_and_the_additions() {
        let rig = rig(Harness::new(), vec![Script::ok(&["text:done"])]);
        let search = McpServer {
            name: "search".to_owned(),
            transport: McpTransport::Http {
                url: "https://mcp.example.org/v1".to_owned(),
            },
            secrets: Vec::new(),
            tools: vec!["find".to_owned()],
        };
        configure(&rig, &["*.npmjs.org", "extra.example.com"], vec![search]);
        post(&rig, "work", None);
        let _ = run_to_end(&rig);
        assert_eq!(
            rig.launcher.owners()[0].egress,
            [
                "*.npmjs.org",
                "api.github.com",
                "api.stub.test",
                "extra.example.com",
                "github.com",
                "mcp.example.org",
            ]
        );
    }

    #[test]
    fn an_agent_with_no_additions_gets_just_the_computed_list() {
        let rig = rig(Harness::new(), vec![Script::ok(&["text:done"])]);
        configure(&rig, &[], Vec::new());
        post(&rig, "work", None);
        let _ = run_to_end(&rig);
        assert_eq!(
            rig.launcher.owners()[0].egress,
            ["api.github.com", "api.stub.test", "github.com"]
        );
    }

    #[test]
    fn the_hosts_the_launcher_refused_reach_the_run_log_once_each() {
        let rig = rig(Harness::new(), vec![Script::ok(&["text:done"])]);
        let launcher = Arc::new(
            ScriptedLauncher::new(vec![Script::ok(&["text:done"])]).with_blocked(vec![vec![
                blocked("evil.example", 3),
                blocked("say \"hi\".example", 1),
            ]]),
        );
        let mut rig = rig;
        rig.executor = RunExecutor::new(
            ExecutorPorts {
                link: rig.link.clone(),
                launcher,
                driver: Arc::new(StubDriver),
                workspace: Arc::new(StubWorkspace {
                    dir: "/work/fogon/FOGO-1".into(),
                    refuse: None,
                }),
                clock: rig.harness.clock.clone(),
                gateway: None,
            },
            ExecutorConfig::default(),
        );
        post(&rig, "work", None);
        let run = run_to_end(&rig);
        let events: Vec<RunEvent> = events_of(&rig, &run.id)
            .into_iter()
            .filter(|event| event.kind == EventKind::EgressBlocked)
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0].payload,
            r#"{"host":"evil.example","reason":"No matching allow rule (default deny)","count":3}"#
        );
        assert!(
            events[1].payload.contains(r#""host":"say \"hi\".example""#),
            "{}",
            events[1].payload
        );
    }

    #[test]
    fn a_launcher_whose_machine_does_not_back_the_allowlist_warns_in_the_log_of_every_run() {
        let mut rig = rig(Harness::new(), vec![]);
        rig.executor = RunExecutor::new(
            ExecutorPorts {
                link: rig.link.clone(),
                launcher: Arc::new(
                    ScriptedLauncher::new(vec![Script::ok(&["text:done"])])
                        .with_warning("sbx policy is not default deny"),
                ),
                driver: Arc::new(StubDriver),
                workspace: Arc::new(StubWorkspace {
                    dir: "/work/fogon/FOGO-1".into(),
                    refuse: None,
                }),
                clock: rig.harness.clock.clone(),
                gateway: None,
            },
            ExecutorConfig::default(),
        );
        post(&rig, "work", None);
        let run = run_to_end(&rig);
        let warnings: Vec<String> = events_of(&rig, &run.id)
            .into_iter()
            .filter(|event| event.kind == EventKind::Text && event.payload.contains("default deny"))
            .map(|event| event.payload)
            .collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].starts_with("egress warning: "),
            "{}",
            warnings[0]
        );
    }

    #[test]
    fn a_run_nothing_refused_has_no_egress_event() {
        let rig = rig(Harness::new(), vec![Script::ok(&["text:done"])]);
        post(&rig, "work", None);
        let run = run_to_end(&rig);
        assert!(
            events_of(&rig, &run.id)
                .iter()
                .all(|event| event.kind != EventKind::EgressBlocked)
        );
    }
}
