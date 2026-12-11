//! `run_real` through its ports, with a fake engine, provider, workspace and terminal. Nothing here
//! spends tokens or needs Docker (AC 41).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::real::{
    AgentInputs, AgentProvider, MIN_FREE_BYTES, RealError, RealPorts, RealReport, RealRequest,
    RealWorkspace, StopTiming, run_real,
};
use super::{
    CaseWorkspace, ClientSignal, ContainerEngine, EngineError, EngineStatus, ImageInfo, Prepared,
    RecordSink, RunOptions, Terminal,
};
use crate::evals::domain::{
    Budget, Case, CommentEffect, ContainerSpec, DEFAULT_CASE_BUDGET, EVAL_TOKEN_CAP, Effects,
    Expectation, Inputs, IssueSpec, Limits, MAX_LINE_BYTES, MAX_MESSAGE_ID_BYTES, MAX_MESSAGE_IDS,
    MAX_RUN_ROOT_BYTES, RunRecord, StreamEvent, ToolCall,
};
use crate::metrics::domain::TokenCounts;
use crate::shared::domain::Secret;

const TOKEN: &str = "sk-ant-oat-the-secret";

struct Script {
    lines: Vec<String>,
    code: i32,
    silent: bool,
    fail: bool,
}

fn script(lines: &[&str], code: i32) -> Script {
    Script {
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        code,
        silent: false,
        fail: false,
    }
}

#[derive(Default)]
struct Engine {
    scripts: Mutex<VecDeque<Script>>,
    calls: Mutex<Vec<String>>,
    running: Mutex<BTreeSet<String>>,
    killed: Mutex<BTreeSet<String>>,
    tokens: Mutex<Vec<Option<String>>>,
    specs: Mutex<Vec<ContainerSpec>>,
    /// How many `kill` calls are recorded but do nothing (an engine that hiccups).
    ignore_kills: AtomicUsize,
    /// Containers whose `docker` client was killed with SIGKILL (`-9`): `run` returns.
    client_gone: Mutex<BTreeSet<String>>,
}

impl Engine {
    fn with(scripts: Vec<Script>) -> Self {
        Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        }
    }
    fn ignoring_kills(self, count: usize) -> Self {
        self.ignore_kills.store(count, Ordering::SeqCst);
        self
    }
    fn stopped(&self, name: &str) -> bool {
        self.was_killed(name) || self.client_gone.lock().unwrap().contains(name)
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn was_killed(&self, name: &str) -> bool {
        self.killed.lock().unwrap().contains(name)
    }
}

impl ContainerEngine for Engine {
    fn status(&self) -> EngineStatus {
        EngineStatus::NotFound
    }
    fn image_present(&self, _: &str) -> Result<bool, EngineError> {
        Ok(true)
    }
    fn image_info(&self, _: &str) -> Result<ImageInfo, EngineError> {
        Err(EngineError("not used".into()))
    }
    fn running(&self, _: &str) -> Result<Vec<String>, EngineError> {
        Ok(vec![])
    }
    fn images(&self, _: &str) -> Result<Vec<String>, EngineError> {
        Ok(vec![])
    }
    fn build(&self, _: &str, _: &str, _: &str, _: &mut dyn FnMut(&str)) -> Result<(), EngineError> {
        Ok(())
    }
    fn run(
        &self,
        spec: &ContainerSpec,
        token: Option<&Secret>,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, EngineError> {
        let name = spec.name.clone();
        self.calls.lock().unwrap().push(format!("run {name}"));
        self.running.lock().unwrap().insert(name.clone());
        self.tokens
            .lock()
            .unwrap()
            .push(token.map(|t| t.expose().to_owned()));
        self.specs.lock().unwrap().push(spec.clone());
        let next = self.scripts.lock().unwrap().pop_front();
        let script = next.unwrap_or_else(|| script(&[], 0));
        for line in &script.lines {
            if self.stopped(&name) {
                break;
            }
            output(line);
        }
        if script.silent {
            let started = Instant::now();
            while !self.stopped(&name) && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let killed = self.stopped(&name);
        self.running.lock().unwrap().remove(&name);
        if script.fail && !killed {
            return Err(EngineError("engine went away".into()));
        }
        Ok(if killed { 137 } else { script.code })
    }
    fn kill(&self, name: &str) {
        self.calls.lock().unwrap().push(format!("kill {name}"));
        let ignored = self
            .ignore_kills
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if !ignored {
            self.killed.lock().unwrap().insert(name.to_owned());
            self.running.lock().unwrap().remove(name);
        }
    }
    fn stop_client(&self, name: &str, signal: ClientSignal) {
        let word = match signal {
            ClientSignal::Terminate => "term",
            ClientSignal::Kill => "kill",
        };
        self.calls
            .lock()
            .unwrap()
            .push(format!("client {word} {name}"));
        if signal == ClientSignal::Kill {
            self.client_gone.lock().unwrap().insert(name.to_owned());
        }
    }
}

/// Lines: `u <id> <model> <input> <output>`, `r <total>`, `o`; `panic` panics; the rest is unparsed.
/// `F <text>` is a final result that says how the turn ended.
struct Provider;

impl AgentProvider for Provider {
    fn name(&self) -> &'static str {
        "claude"
    }
    fn turn_args(&self, message: &str, model: Option<&str>, _: u32) -> Vec<String> {
        let mut args = vec!["-p".to_owned(), message.to_owned()];
        if let Some(model) = model {
            args.extend(["--model".to_owned(), model.to_owned()]);
        }
        args
    }
    fn login_probe_args(&self) -> Vec<String> {
        vec!["auth".into(), "status".into()]
    }
    fn parse_line(&self, line: &str) -> Option<StreamEvent> {
        let parts: Vec<&str> = line.split(' ').collect();
        match parts.as_slice() {
            ["panic"] => panic!("the provider failed"),
            ["o"] => Some(StreamEvent::Other),
            ["r", total] => Some(StreamEvent::Result {
                total: total.parse().ok()?,
                num_turns: None,
            }),
            ["r", total, turns] => Some(StreamEvent::Result {
                total: total.parse().ok()?,
                num_turns: Some(turns.parse().ok()?),
            }),
            // `c <call id> <label>`: one tool call (a label may hold spaces).
            ["c", call, label @ ..] => Some(StreamEvent::Usage {
                id: "calls".into(),
                model: "m".into(),
                tokens: TokenCounts::default(),
                calls: vec![ToolCall {
                    id: (*call).into(),
                    label: label.join(" "),
                }],
            }),
            ["u", id, model, input, output] => Some(StreamEvent::Usage {
                id: (*id).into(),
                model: (*model).into(),
                tokens: TokenCounts {
                    input: input.parse().ok()?,
                    output: output.parse().ok()?,
                    cache_read: 0,
                    cache_write: 0,
                },
                calls: vec![],
            }),
            _ => None,
        }
    }
    fn result_text(&self, line: &str) -> Option<String> {
        line.strip_prefix("F ").map(str::to_owned)
    }
}

#[derive(Default)]
struct Counter(AtomicU32);

impl Counter {
    fn get(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }
    fn bump(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

struct Ws {
    message: String,
    /// The model the run passes to the provider.
    model: Option<String>,
    image: String,
    without_image: bool,
    free: u64,
    /// After this many asks, `free_bytes` reports no free space.
    low_after: Option<usize>,
    asked_free: AtomicUsize,
    disk: AtomicU64,
    materialized: Counter,
}

impl Ws {
    fn new() -> Self {
        Self {
            message: "step: in_dev".into(),
            model: None,
            image: "image-1".into(),
            without_image: false,
            free: MIN_FREE_BYTES,
            low_after: None,
            asked_free: AtomicUsize::new(0),
            disk: AtomicU64::new(0),
            materialized: Counter::default(),
        }
    }
    fn inputs(&self, case: &Case) -> Inputs {
        Inputs {
            case_blob: case.id.clone(),
            fixture_tree: "tree".into(),
            image: (!self.without_image).then(|| self.image.clone()),
            brief_version: 1,
            rubric_version: 0,
            runner: String::new(),
            provider: None,
            provider_version: None,
            model: self.model.clone(),
        }
    }
}

impl CaseWorkspace for Ws {
    type Handle = u8;
    fn materialize(&self, case: &Case) -> Result<Prepared<u8>, String> {
        self.materialized.bump();
        Ok(Prepared {
            handle: 1,
            inputs: self.inputs(case),
        })
    }
    fn collect(&self, _: &u8, _: &Case) -> Result<Effects, String> {
        Ok(Effects {
            assignee: None,
            comments: vec![CommentEffect {
                author: "agent".into(),
                parent: None,
                body: format!("the agent echoed {TOKEN}"),
            }],
            metadata: BTreeMap::new(),
            created_issues: vec![],
            prs: vec![],
            branches: BTreeMap::new(),
            unsupported_calls: vec![],
            problems: vec![],
            collect_error: None,
        })
    }
    fn discard(&self, _: u8) {}
    fn keep(&self, _: u8) -> String {
        String::new()
    }
}

impl RealWorkspace for Ws {
    fn agent_inputs(&self, _: &Case) -> Result<AgentInputs, String> {
        Ok(AgentInputs {
            message: self.message.clone(),
            model: self.model.clone(),
        })
    }
    fn container_spec(
        &self,
        _: &u8,
        name: &str,
        args: &[String],
        _: &Case,
    ) -> Result<ContainerSpec, String> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        ContainerSpec::new(name, "fogon-eval:t", (1000, 1000), "/run/root", &args)
            .map_err(|e| e.to_string())
    }
    fn run_root_bytes(&self, _: &u8) -> u64 {
        self.disk.load(Ordering::SeqCst)
    }
    fn free_bytes(&self) -> u64 {
        let asked = self.asked_free.fetch_add(1, Ordering::SeqCst);
        if self.low_after.is_some_and(|after| asked >= after) {
            return 0;
        }
        self.free
    }
}

struct Tty {
    available: bool,
    answer: bool,
    asked: Vec<String>,
}

impl Terminal for Tty {
    fn available(&self) -> bool {
        self.available
    }
    fn hidden(&mut self, _: &str) -> std::io::Result<String> {
        unreachable!("run_real never asks for a secret")
    }
    fn confirm(&mut self, question: &str) -> std::io::Result<bool> {
        self.asked.push(question.to_owned());
        Ok(self.answer)
    }
}

#[derive(Default)]
struct Sink(Mutex<Vec<RunRecord>>);

impl RecordSink for Sink {
    fn store(&self, record: &RunRecord) -> Result<(), String> {
        self.0.lock().unwrap().push(record.clone());
        Ok(())
    }
}

fn case(id: &str, budget: Option<u64>) -> Case {
    Case {
        version: 1,
        id: id.into(),
        description: "d".into(),
        fixture: "f".into(),
        repository: "r".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
            title: "t".into(),
            description_file: "d.md".into(),
            metadata: BTreeMap::new(),
            comments: vec![],
            parent: None,
        },
        prs: vec![],
        checks: vec![],
        model: None,
        limits: Limits::default(),
        budget: Budget { tokens: budget },
        expect: Expectation::default(),
    }
}

struct World {
    ws: Ws,
    engine: Engine,
    sink: Sink,
    tty: Tty,
    out: Vec<u8>,
    timing: StopTiming,
    interrupt: std::sync::Arc<AtomicBool>,
}

/// Intervals short enough that a test of the escalation takes milliseconds.
fn quick() -> StopTiming {
    StopTiming {
        retry: Duration::from_millis(5),
        // Generous against a loaded machine: the retry must land well inside it.
        grace: Duration::from_millis(400),
        kill_after: Duration::from_millis(10),
        poll: Duration::from_millis(5),
    }
}

impl World {
    fn new(ws: Ws, engine: Engine) -> Self {
        Self {
            timing: StopTiming::default(),
            ws,
            engine,
            sink: Sink::default(),
            tty: Tty {
                available: true,
                answer: true,
                asked: vec![],
            },
            out: vec![],
            interrupt: std::sync::Arc::default(),
        }
    }

    fn run(&mut self, cases: &[Case], only: &[String]) -> Result<RealReport, RealError> {
        let token = Secret::new(TOKEN);
        let request = RealRequest {
            cases,
            only,
            repeat: 1,
            options: RunOptions::default(),
            token: &token,
            run_id: "r",
            price_micro_usd_per_mtok: 3_000_000,
            timing: self.timing,
            jobs: 1,
            interrupt: &self.interrupt,
        };
        let ports = RealPorts {
            workspace: &self.ws,
            engine: &self.engine,
            provider: &Provider,
            sink: &self.sink,
            terminal: &mut self.tty,
        };
        run_real(ports, &request, &mut self.out)
    }

    fn output(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
}

fn ready(engine: Engine) -> World {
    World::new(Ws::new(), engine)
}

fn tokens_of(report: &RealReport) -> Vec<u64> {
    report
        .runs
        .iter()
        .map(|r| {
            r.record.turns[0]
                .usage
                .iter()
                .map(|u| u.input + u.output + u.cache_read + u.cache_write)
                .sum()
        })
        .collect()
}

#[test]
fn only_names_the_cases_to_run_and_an_unknown_one_is_refused() {
    let mut world = ready(Engine::default());
    let cases = [case("c1", None), case("c2", None)];
    let report = world.run(&cases, &["c2".to_owned()]).unwrap();
    let ran: Vec<_> = report.runs.iter().map(|r| r.record.case.as_str()).collect();
    assert_eq!(ran, ["c2"]);
    let named = world.run(&cases, &["nope".to_owned()]).unwrap_err();
    assert_eq!(named.0, "no such case: nope");
}

#[test]
fn an_empty_suite_has_nothing_to_run_and_nothing_starts() {
    let mut world = ready(Engine::default());
    let report = world.run(&[], &[]).unwrap();
    assert_eq!(report.runs.len(), 0);
    assert!(world.output().contains("nothing to evaluate"));
    assert_eq!(world.engine.calls().len(), 0);
    assert_eq!((world.ws.materialized.get(), world.tty.asked.len()), (0, 0));
}

#[test]
fn a_plan_over_the_cap_is_refused_before_the_question_and_before_anything_is_built() {
    let mut world = ready(Engine::default());
    // Three cases at 20,000,000 each: 60,000,000.
    let cases = [
        case("c1", Some(20_000_000)),
        case("c2", Some(20_000_000)),
        case("c3", Some(20_000_000)),
    ];
    let error = world.run(&cases, &[]).unwrap_err();
    assert_eq!(
        error.0,
        "plan needs about 60000000 tokens, over the 50000000 cap: narrow it with --case"
    );
    assert_eq!(world.tty.asked.len(), 0);
    assert_eq!(world.ws.materialized.get(), 0);
    assert_eq!(world.engine.calls().len(), 0);
    assert_eq!(EVAL_TOKEN_CAP, 50_000_000);
}

#[test]
fn a_case_without_a_budget_is_planned_at_what_real_runs_spend() {
    // D86: a real run spent about 195,000 tokens; a case with no budget is planned at twice that.
    assert_eq!(DEFAULT_CASE_BUDGET, 400_000);
    let mut world = ready(Engine::default());
    world.run(&[case("c1", None)], &[]).unwrap();
    assert!(
        world.tty.asked[0].starts_with("Spend up to 400000 tokens"),
        "{:?}",
        world.tty.asked
    );
}

#[test]
fn the_question_names_the_estimate_the_cap_and_the_runs() {
    let mut world = ready(Engine::default());
    world.run(&[case("c1", Some(1_000_000))], &[]).unwrap();
    assert_eq!(
        world.tty.asked,
        ["Spend up to 1000000 tokens (~$3.00 at API prices; cap 50000000) on 1 runs? [y/N]"]
    );
}

#[test]
fn without_a_terminal_or_a_yes_nothing_is_built() {
    let cases = [case("c1", None)];
    let mut world = ready(Engine::default());
    world.tty.available = false;
    let error = world.run(&cases, &[]).unwrap_err();
    assert_eq!(
        error.0,
        "eval run needs an interactive terminal to confirm spending"
    );
    let mut world = ready(Engine::default());
    world.tty.answer = false;
    assert!(world.run(&cases, &[]).is_err());
    assert_eq!(world.ws.materialized.get(), 0);
    assert_eq!(world.engine.calls().len(), 0);
    assert_eq!(world.tty.asked.len(), 1);
}

#[test]
fn too_little_disk_refuses_before_a_run_is_built() {
    let mut world = ready(Engine::default());
    world.ws.free = MIN_FREE_BYTES - 1;
    assert!(world.run(&[case("c1", None)], &[]).is_err());
    assert_eq!(world.ws.materialized.get(), 0);
}

#[test]
fn crossing_the_cap_kills_the_container_and_nothing_else_starts() {
    let first = script(
        &[
            "u a m 20000000 0",
            "u a m 20000000 0",   // the same message again: counted once
            "u a m 5 0",          // a forged lower usage: the total does not drop
            "u sub m 10000000 0", // a subagent's message: counted
            "r 35000000",         // a result total above the live sum: kept
        ],
        0,
    );
    let second = script(
        &[
            "u b m 10000000 0",
            "u c m 6000000 0",
            "u d m 10 0",
            "u e m 10 0",
        ],
        0,
    );
    let mut world = ready(Engine::with(vec![first, second]));
    let cases = [
        case("c1", Some(100)),
        case("c2", Some(100)),
        case("c3", Some(100)),
    ];
    let report = world.run(&cases, &[]).unwrap();

    assert_eq!(report.runs.len(), 2);
    assert_eq!(tokens_of(&report), [35_000_000, 16_000_000]);
    assert_eq!(report.runs[0].record.turns[0].outcome, "exited");
    assert_eq!(report.runs[1].record.turns[0].outcome, "budget");
    assert!(world.engine.was_killed("fogon-eval-r-2"));
    assert_eq!(
        world.engine.calls(),
        [
            "run fogon-eval-r-1",
            "run fogon-eval-r-2",
            "kill fogon-eval-r-2"
        ]
    );
    assert_eq!(report.not_run, ["c3: not run (budget)"]);
    assert_eq!(report.tokens, 51_000_000);
    assert!(world.engine.running.lock().unwrap().is_empty());
}

#[test]
fn a_run_that_would_pass_the_cap_by_its_budget_is_not_started() {
    let first = script(&["u a m 45000000 0"], 0);
    let mut world = ready(Engine::with(vec![first]));
    let cases = [case("c1", Some(100)), case("c2", Some(10_000_000))];
    let report = world.run(&cases, &[]).unwrap();
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.not_run, ["c2: not run (budget)"]);
    assert_eq!(world.engine.calls().len(), 1);
}

#[test]
fn partial_usage_is_recorded_and_counted_on_refused_crashed_and_timeout() {
    let refused = script(
        &[
            "u a m 100 0",
            "preflight: a key was found at /eval/home/.ssh",
        ],
        3,
    );
    let mut world = ready(Engine::with(vec![refused]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "refused");
    assert_eq!(report.runs[0].record.turns[0].exit_code, Some(3));
    assert_eq!(report.tokens, 100);

    let mut crashed = script(&["u a m 70 0"], 0);
    crashed.fail = true;
    let mut world = ready(Engine::with(vec![crashed]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert_eq!(report.runs[0].record.turns[0].usage[0].input, 70);
    assert_eq!(report.runs[0].record.turns[0].exit_code, None);
    assert_eq!(report.runs.len(), 1);

    let mut silent = script(&["u a m 40 0"], 0);
    silent.silent = true;
    let mut world = ready(Engine::with(vec![silent]));
    let mut timed = case("c1", None);
    timed.limits.timeout_seconds = 1;
    let report = world.run(&[timed], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "timeout");
    assert_eq!(report.tokens, 40);
}

#[test]
fn a_refused_container_records_the_finding_and_stops_the_invocation() {
    let refused = script(&["preflight: GH_TOKEN is set"], 3);
    let mut world = ready(Engine::with(vec![refused]));
    let cases = [case("c1", Some(1_000_000)), case("c2", Some(1_000_000))];
    let report = world.run(&cases, &[]).unwrap();
    assert_eq!(report.runs.len(), 1);
    assert_eq!(
        report.runs[0].finding.as_deref(),
        Some("preflight: GH_TOKEN is set")
    );
    assert_eq!(report.not_run.len(), 1);
    assert!(report.not_run[0].ends_with("not run (stopped after a refused run)"));
}

#[test]
fn a_failed_turn_says_why_from_the_result_line_with_the_token_redacted() {
    // The confirmation run: exit 1, no tokens, and nothing said why.
    let result = format!("F authentication_failed: bad key {TOKEN}");
    let failed = script(&["starting", result.as_str()], 1);
    let mut world = ready(Engine::with(vec![failed]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    let turn = &report.runs[0].record.turns[0];
    assert_eq!(turn.outcome, "exited");
    assert_eq!(turn.exit_code, Some(1));
    let reason = turn.reason.as_deref().unwrap();
    assert!(reason.contains("authentication_failed"), "{reason}");
    assert!(reason.contains("bad key [redacted]"), "{reason}");
    assert!(!reason.contains(TOKEN));
    assert_eq!(report.runs[0].finding.as_deref(), Some(reason));
}

#[test]
fn a_failed_turn_without_a_result_line_gives_its_last_line_and_a_clean_one_gives_none() {
    let failed = script(&["first", &format!("died with {TOKEN} in it")], 2);
    let clean = script(&["done"], 0);
    let mut world = ready(Engine::with(vec![failed, clean]));
    let report = world
        .run(&[case("c1", None), case("c2", None)], &[])
        .unwrap();
    assert_eq!(
        report.runs[0].record.turns[0].reason.as_deref(),
        Some("died with [redacted] in it")
    );
    assert_eq!(report.runs[1].record.turns[0].reason, None);
    assert_eq!(report.runs[1].finding, None);
}

#[test]
fn a_run_that_ended_badly_without_a_token_failed_before_the_model_answered() {
    let early = script(&["boom"], 1);
    let spent_then_failed = script(&["u a m 10 0"], 1);
    let clean = script(&["u b m 10 0"], 0);
    let mut world = ready(Engine::with(vec![early, spent_then_failed, clean]));
    let cases = [
        case("c1", Some(100)),
        case("c2", Some(100)),
        case("c3", Some(100)),
    ];
    let report = world.run(&cases, &[]).unwrap();
    let early: Vec<bool> = report
        .runs
        .iter()
        .map(super::real::RealRunReport::failed_before_model)
        .collect();
    assert_eq!(early[..3], [true, false, false]);
}

#[test]
fn a_token_cut_by_the_length_bound_is_redacted_before_the_cut() {
    let long = format!("{}{TOKEN}", "x".repeat(190));
    let failed = script(&[long.as_str()], 1);
    let mut world = ready(Engine::with(vec![failed]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    let reason = report.runs[0].record.turns[0].reason.as_deref().unwrap();
    assert!(reason.chars().count() <= 200, "{reason}");
    assert!(!reason.contains("sk-ant"), "{reason}");
}

#[test]
fn a_silent_container_is_killed_on_the_turns_own_clock_and_none_is_left_running() {
    let mut silent = script(&[], 0);
    silent.silent = true;
    let mut world = ready(Engine::with(vec![silent]));
    let mut case = case("c1", None);
    case.limits.timeout_seconds = 1;
    let started = Instant::now();
    let report = world.run(&[case], &[]).unwrap();
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(report.runs[0].record.turns[0].outcome, "timeout");
    assert!(
        world
            .engine
            .calls()
            .contains(&"kill fogon-eval-r-1".to_owned())
    );
    assert!(world.engine.running.lock().unwrap().is_empty());
}

#[test]
fn a_panic_in_the_provider_still_kills_the_container() {
    let mut world = ready(Engine::with(vec![script(&["u a m 1 0", "panic"], 0)]));
    let cases = [case("c1", None)];
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = world.run(&cases, &[]);
    }));
    assert!(outcome.is_err());
    assert!(
        world
            .engine
            .calls()
            .contains(&"kill fogon-eval-r-1".to_owned())
    );
    assert!(world.engine.running.lock().unwrap().is_empty());
}

#[test]
fn an_overlong_line_kills_the_container_and_unparsed_lines_are_counted() {
    let long = "x".repeat(MAX_LINE_BYTES + 1);
    let mut world = ready(Engine::with(vec![
        script(&["not json", "still not", "u a m 1 0"], 0),
        script(&["u a m 1 0", &long, "u b m 5 0"], 0),
    ]));
    let report = world
        .run(&[case("c1", None), case("c2", None)], &[])
        .unwrap();
    assert_eq!(report.runs[0].unparsed, 2);
    assert_eq!(report.runs[1].record.turns[0].outcome, "crashed");
    assert_eq!(tokens_of(&report)[1], 1);
    assert!(world.engine.was_killed("fogon-eval-r-2"));
}

#[test]
fn a_run_root_over_its_limit_kills_the_container() {
    let mut world = ready(Engine::with(vec![script(&["u a m 1 0", "o"], 0)]));
    world
        .ws
        .disk
        .store(MAX_RUN_ROOT_BYTES + 1, Ordering::SeqCst);
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert!(world.engine.was_killed("fogon-eval-r-1"));
}

/// A container that crosses the cap and then goes quiet, so only a kill ends it.
fn over_the_cap_and_silent() -> Script {
    let mut stuck = script(&["u a m 60000000 0"], 0);
    stuck.silent = true;
    stuck
}

fn count(calls: &[String], what: &str) -> usize {
    calls.iter().filter(|c| c.as_str() == what).count()
}

#[test]
fn a_kill_the_engine_ignores_is_retried_until_the_container_is_gone() {
    // AC 70 (S1), first half: the engine drops the first `kill`.
    let engine = Engine::with(vec![over_the_cap_and_silent()]).ignoring_kills(1);
    let mut world = ready(engine);
    world.timing = quick();
    let cases = [case("c1", Some(100))];
    let report = world.run(&cases, &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "budget");
    let calls = world.engine.calls();
    assert!(count(&calls, "kill fogon-eval-r-1") >= 2, "{calls:?}");
    assert!(world.engine.was_killed("fogon-eval-r-1"));
    // The retry worked inside the grace: the client is left alone.
    assert!(!calls.iter().any(|c| c.starts_with("client")), "{calls:?}");
}

#[test]
fn when_every_kill_is_ignored_the_client_gets_sigterm_then_sigkill_and_run_returns() {
    // AC 70 (S1), second half; D1: one last `kill` by name after the client is gone.
    let engine = Engine::with(vec![over_the_cap_and_silent()]).ignoring_kills(usize::MAX);
    let mut world = ready(engine);
    world.timing = quick();
    let cases = [case("c1", Some(100))];
    let report = world.run(&cases, &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "budget");
    let calls = world.engine.calls();
    let at = |what: &str| calls.iter().position(|c| c == what).unwrap_or(usize::MAX);
    let (term, kill) = (
        at("client term fogon-eval-r-1"),
        at("client kill fogon-eval-r-1"),
    );
    assert!(term < kill, "{calls:?}");
    let last_kill = calls.iter().rposition(|c| c == "kill fogon-eval-r-1");
    assert!(last_kill > Some(kill), "{calls:?}");
}

#[test]
fn a_message_id_over_128_bytes_is_unparsed_and_adds_no_usage() {
    // AC 71 (S2)
    let long = format!("u {} m 1000 0", "i".repeat(MAX_MESSAGE_ID_BYTES + 1));
    let fits = format!("u {} m 7 0", "i".repeat(MAX_MESSAGE_ID_BYTES));
    let mut world = ready(Engine::with(vec![script(&[&long, &fits], 0)]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(report.runs[0].unparsed, 1);
    assert_eq!(tokens_of(&report)[0], 7);
}

#[test]
fn a_stream_with_too_many_distinct_ids_kills_the_container_as_crashed() {
    // AC 71 (S2): 100,001 distinct ids.
    let lines: Vec<String> = (0..=MAX_MESSAGE_IDS)
        .map(|n| format!("u id{n} m 0 0"))
        .collect();
    let flood = Script {
        lines,
        code: 0,
        silent: true,
        fail: false,
    };
    let mut world = ready(Engine::with(vec![flood]));
    world.timing = quick();
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert!(world.engine.was_killed("fogon-eval-r-1"));
}

#[test]
fn an_interrupt_stops_the_running_container_and_starts_nothing_more() {
    // AC 78 (core part): the caller's flag goes through the kill escalation.
    let silent = Script {
        lines: vec![],
        code: 0,
        silent: true,
        fail: false,
    };
    let mut world = ready(Engine::with(vec![silent]));
    world.timing = quick();
    let flag = std::sync::Arc::clone(&world.interrupt);
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::SeqCst);
    });
    let report = world
        .run(&[case("c1", None), case("c2", None)], &[])
        .unwrap();
    setter.join().unwrap();
    assert!(report.interrupted);
    assert!(world.engine.was_killed("fogon-eval-r-1"));
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert_eq!(report.runs[0].finding.as_deref(), Some("interrupted"));
    assert_eq!(report.not_run, ["c2: not run (interrupted)"]);
    assert!(world.output().contains("(interrupted)"));
    assert_eq!(
        world
            .engine
            .calls()
            .iter()
            .filter(|c| c.starts_with("run "))
            .count(),
        1
    );
}

#[test]
fn a_plan_whose_budgets_would_wrap_is_refused_instead_of_passing() {
    // AC 72 (S3): u64::MAX twice and two small ones wrap to a few tokens.
    let mut world = ready(Engine::default());
    let cases = [case("c1", Some(u64::MAX)), case("c2", Some(10))];
    let error = world.run(&cases, &[]).unwrap_err();
    assert_eq!(
        error.0,
        "plan needs about 18446744073709551615 tokens, over the 50000000 cap: narrow it with --case"
    );
    assert_eq!(world.tty.asked.len(), 0);
    assert_eq!(world.ws.materialized.get(), 0);
}

#[test]
fn a_silent_container_that_fills_the_disk_is_killed_before_its_timeout() {
    // AC 74 (S5): it prints nothing, the run root grows.
    let mut silent = script(&[], 0);
    silent.silent = true;
    let mut world = ready(Engine::with(vec![silent]));
    world.timing = quick();
    world
        .ws
        .disk
        .store(MAX_RUN_ROOT_BYTES + 1, Ordering::SeqCst);
    let started = Instant::now();
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    // The case's own timeout is 1800 seconds.
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert!(world.engine.was_killed("fogon-eval-r-1"));
}

#[test]
fn the_token_goes_only_to_the_engine_and_never_to_a_record_or_the_output() {
    let leak = format!("preflight: saw {TOKEN} in the environment");
    let mut world = ready(Engine::with(vec![
        script(&["u a m 1 0"], 0),
        script(&[&leak], 3),
    ]));
    let report = world
        .run(&[case("c1", None), case("c2", None)], &[])
        .unwrap();
    assert_eq!(
        *world.engine.tokens.lock().unwrap(),
        [Some(TOKEN.to_owned()), Some(TOKEN.to_owned())]
    );
    for spec in world.engine.specs.lock().unwrap().iter() {
        assert!(spec.with_token);
        let shown = format!("{spec:?}");
        assert!(!shown.contains(TOKEN));
    }
    let stored = format!("{:?}", world.sink.0.lock().unwrap());
    assert!(!stored.contains(TOKEN));
    assert!(stored.contains("the agent echoed [redacted]"));
    assert!(!world.output().contains(TOKEN));
    assert_eq!(
        report.runs[1].finding.as_deref(),
        Some("preflight: saw [redacted] in the environment")
    );
}

fn models_of(world: &World) -> Vec<Option<String>> {
    world
        .engine
        .specs
        .lock()
        .unwrap()
        .iter()
        .map(|spec| {
            let at = spec.args.iter().position(|a| a == "--model")?;
            spec.args.get(at + 1).cloned()
        })
        .collect()
}

#[test]
fn the_run_passes_the_model_of_the_workspace_to_the_provider() {
    let mut world = ready(Engine::default());
    world.ws.model = Some("sonnet".into());
    world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(models_of(&world), [Some("sonnet".to_owned())]);
}

#[test]
fn a_run_without_a_model_passes_no_model_flag() {
    let mut world = ready(Engine::default());
    world.run(&[case("c1", None)], &[]).unwrap();
    assert_eq!(models_of(&world), [None]);
}

#[test]
fn a_real_run_records_how_the_agent_worked() {
    let mut world = ready(Engine::with(vec![script(
        &[
            "u a m 100 0",
            "c t1 Read",
            "c t2 Bash: git push",
            "c t2 Bash: git push", // the same call again: kept once
            "r 100 9",
        ],
        0,
    )]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    let turn = &report.runs[0].record.turns[0];
    assert_eq!(turn.num_turns, Some(9));
    assert_eq!(turn.tool_calls, ["Read", "Bash: git push"]);
    assert_eq!(turn.tool_calls_omitted, 0);
}

#[test]
fn a_run_without_a_result_line_has_no_turns_and_no_calls() {
    let mut world = ready(Engine::with(vec![script(&["u a m 100 0"], 0)]));
    let report = world.run(&[case("c1", None)], &[]).unwrap();
    let turn = &report.runs[0].record.turns[0];
    assert_eq!((turn.num_turns, turn.tool_calls.len()), (None, 0));
}

// ---- `--jobs`: runs in parallel ------------------------------------------------------------

/// What the gated engine's runs share: who is in flight, who finished, who was killed.
#[derive(Default)]
struct GateState {
    in_flight: Vec<String>,
    max_in_flight: usize,
    started: Vec<String>,
    /// The runs in flight when each one started.
    others_at_start: BTreeMap<String, Vec<String>>,
    finished: BTreeSet<String>,
    killed: BTreeSet<String>,
    flags: BTreeSet<String>,
    open: bool,
}

type Body = Box<dyn Fn(&Gated, &str, &mut dyn FnMut(&str)) + Send + Sync>;

/// An engine whose runs are the test's own closures, so that a test decides who waits for whom.
struct Gated {
    state: Mutex<GateState>,
    changed: Condvar,
    body: Body,
}

const WAIT: Duration = Duration::from_secs(10);

impl Gated {
    fn new(body: impl Fn(&Self, &str, &mut dyn FnMut(&str)) + Send + Sync + 'static) -> Self {
        Self {
            state: Mutex::default(),
            changed: Condvar::new(),
            body: Box::new(body),
        }
    }
    /// Waits until `ready` holds; a test that waits for what never comes fails after `WAIT`.
    fn wait_for(&self, what: &str, ready: impl Fn(&GateState) -> bool) {
        let state = self.state.lock().unwrap();
        let (_state, result) = self
            .changed
            .wait_timeout_while(state, WAIT, |s| !ready(s))
            .unwrap();
        assert!(!result.timed_out(), "timed out waiting for {what}");
    }
    fn update(&self, change: impl FnOnce(&mut GateState)) {
        change(&mut self.state.lock().unwrap());
        self.changed.notify_all();
    }
    fn flag(&self, name: &str) {
        self.update(|s| {
            s.flags.insert(name.to_owned());
        });
    }
    fn wait_flag(&self, name: &str) {
        self.wait_for(name, |s| s.flags.contains(name));
    }
    fn wait_finished(&self, name: &str) {
        self.wait_for(name, |s| s.finished.contains(name));
    }
    fn wait_killed(&self, name: &str) {
        self.wait_for(name, |s| s.killed.contains(name));
    }
}

impl ContainerEngine for Gated {
    fn status(&self) -> EngineStatus {
        EngineStatus::NotFound
    }
    fn image_present(&self, _: &str) -> Result<bool, EngineError> {
        Ok(true)
    }
    fn image_info(&self, _: &str) -> Result<ImageInfo, EngineError> {
        Err(EngineError("not used".into()))
    }
    fn running(&self, _: &str) -> Result<Vec<String>, EngineError> {
        Ok(vec![])
    }
    fn images(&self, _: &str) -> Result<Vec<String>, EngineError> {
        Ok(vec![])
    }
    fn build(&self, _: &str, _: &str, _: &str, _: &mut dyn FnMut(&str)) -> Result<(), EngineError> {
        Ok(())
    }
    fn run(
        &self,
        spec: &ContainerSpec,
        _: Option<&Secret>,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, EngineError> {
        let name = spec.name.clone();
        self.update(|s| {
            let others = s.in_flight.clone();
            s.others_at_start.insert(name.clone(), others);
            s.in_flight.push(name.clone());
            s.max_in_flight = s.max_in_flight.max(s.in_flight.len());
            s.started.push(name.clone());
        });
        (self.body)(self, &name, output);
        let killed = self.state.lock().unwrap().killed.contains(&name);
        self.update(|s| {
            s.in_flight.retain(|n| *n != name);
            s.finished.insert(name.clone());
        });
        Ok(if killed { 137 } else { 0 })
    }
    fn kill(&self, name: &str) {
        self.update(|s| {
            s.killed.insert(name.to_owned());
        });
    }
    fn stop_client(&self, _: &str, _: ClientSignal) {}
}

fn jobs_world() -> (Ws, Sink) {
    (Ws::new(), Sink::default())
}

/// What the invocation printed so far, shared so that a run's body can wait for a line: a line
/// is printed only after the scheduler took in the run it reports.
#[derive(Default)]
struct Printed {
    text: Mutex<String>,
    changed: Condvar,
}

impl Printed {
    fn wait_for_line(&self, what: &str) {
        let text = self.text.lock().unwrap();
        let (_text, result) = self
            .changed
            .wait_timeout_while(text, WAIT, |t| !t.contains(what))
            .unwrap();
        assert!(!result.timed_out(), "timed out waiting for the line {what}");
    }
}

struct PrintedWriter(Arc<Printed>);

impl Write for PrintedWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .text
            .lock()
            .unwrap()
            .push_str(&String::from_utf8_lossy(bytes));
        self.0.changed.notify_all();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// One invocation of `run_real` over the gated engine, with `jobs` runs at once.
fn run_gated(
    engine: &Gated,
    jobs: u32,
    cases: &[Case],
    interrupt: &AtomicBool,
) -> (Result<RealReport, RealError>, String, Sink) {
    run_gated_printing(engine, jobs, cases, interrupt, &Arc::default())
}

/// [`run_gated`] that prints into `printed`, which a run's body may wait on.
fn run_gated_printing(
    engine: &Gated,
    jobs: u32,
    cases: &[Case],
    interrupt: &AtomicBool,
    printed: &Arc<Printed>,
) -> (Result<RealReport, RealError>, String, Sink) {
    let (ws, sink) = jobs_world();
    let token = Secret::new(TOKEN);
    let request = RealRequest {
        cases,
        only: &[],
        repeat: 1,
        options: RunOptions::default(),
        token: &token,
        run_id: "r",
        price_micro_usd_per_mtok: 3_000_000,
        timing: quick(),
        jobs,
        interrupt,
    };
    let mut tty = Tty {
        available: true,
        answer: true,
        asked: vec![],
    };
    let mut out = PrintedWriter(Arc::clone(printed));
    let result = run_real(
        RealPorts {
            workspace: &ws,
            engine,
            provider: &Provider,
            sink: &sink,
            terminal: &mut tty,
        },
        &request,
        &mut out,
    );
    let text = printed.text.lock().unwrap().clone();
    (result, text, sink)
}

fn many_cases(count: usize, budget: Option<u64>) -> Vec<Case> {
    (1..=count)
        .map(|n| case(&format!("c{n}"), budget))
        .collect()
}

fn container(n: usize) -> String {
    format!("fogon-eval-r-{n}")
}

#[test]
fn jobs_4_runs_four_at_once_never_more_and_finishes_all() {
    let engine = Gated::new(|gate, _, _| gate.wait_for("the release", |s| s.open));
    let cases = many_cases(4, Some(100));
    let interrupt = AtomicBool::new(false);
    let (result, _, sink) = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_gated(&engine, 4, &cases, &interrupt));
        engine.wait_for("four runs at once", |s| s.in_flight.len() == 4);
        engine.update(|s| s.open = true);
        run.join().unwrap()
    });
    let report = result.unwrap();
    assert_eq!(report.runs.len(), 4);
    assert_eq!(sink.0.lock().unwrap().len(), 4);
    assert_eq!(engine.state.lock().unwrap().max_in_flight, 4);
}

#[test]
fn lines_and_runs_are_in_plan_order_even_when_runs_finish_out_of_order() {
    // The first three run together and finish in reverse; the others follow at once.
    let engine = Gated::new(|gate, name, output| {
        let n: usize = name.rsplit('-').next().unwrap().parse().unwrap();
        if n < 3 {
            gate.wait_finished(&container(n + 1));
        }
        output(&format!("u m{n} m {} 0", n * 1000));
    });
    let cases = many_cases(3, Some(100));
    let (result, out, _) = run_gated(&engine, 3, &cases, &AtomicBool::new(false));
    let report = result.unwrap();
    let lines: Vec<&str> = out.lines().filter(|l| l.contains(" #")).collect();
    assert_eq!(
        lines,
        [
            "c1 #1: exited, 1000 tokens (total 1000)",
            "c2 #1: exited, 2000 tokens (total 3000)",
            "c3 #1: exited, 3000 tokens (total 6000)",
        ]
    );
    assert_eq!(tokens_of(&report), [1000, 2000, 3000]);
    assert_eq!(report.tokens, 6_000);
    let repeats: Vec<_> = report.runs.iter().map(|r| r.repeat).collect();
    assert_eq!(repeats, [0, 0, 0]);
}

#[test]
fn a_run_waits_for_the_reservations_in_flight_and_is_not_run_when_it_still_does_not_fit() {
    // Four cases of 10M each (plan 40M, under the cap). The first run spends 35M, the second 2M: the
    // third (10M) does not fit while the second is in flight (35M + 10M + 10M) and does after it
    // (37M + 10M); the fourth does not fit even alone (47M + 10M).
    //
    // The second run ends only after the invocation printed the first one's line, which it does
    // once it took that run in: were the second to end first, the third would fit beside the first
    // (2M + 10M + 10M) and nothing would wait for anything.
    let printed = Arc::new(Printed::default());
    let seen = Arc::clone(&printed);
    let engine = Gated::new(move |_, name, output| match name {
        n if n == container(1) => output("u a m 35000000 0"),
        n if n == container(2) => {
            seen.wait_for_line("c1 #1");
            output("u b m 2000000 0");
        }
        _ => output("u c m 10000000 0"),
    });
    let cases = many_cases(4, Some(10_000_000));
    let (result, _, _) = run_gated_printing(&engine, 2, &cases, &AtomicBool::new(false), &printed);
    let report = result.unwrap();
    assert_eq!(report.runs.len(), 3);
    assert_eq!(report.not_run, ["c4: not run (budget)"]);
    assert_eq!(report.tokens, 47_000_000);
    let state = engine.state.lock().unwrap();
    assert_eq!(state.others_at_start[&container(3)], Vec::<String>::new());
    assert!(!state.started.contains(&container(4)));
}

#[test]
fn live_tokens_of_two_running_containers_are_summed_against_the_cap() {
    let engine = Gated::new(|gate, name, output| {
        if name == container(1) {
            output("u a m 20000000 0");
            gate.flag("a1");
            gate.wait_flag("b1");
            output("u a2 m 15000000 0"); // 20M + 20M + 15M: over the 50M cap
            gate.wait_killed(&container(1));
            gate.flag("a-killed");
        } else {
            output("u b m 20000000 0");
            gate.flag("b1");
            gate.wait_flag("a-killed");
            output("u b2 m 1 0"); // the total is already over the cap
            gate.wait_killed(&container(2));
        }
    });
    let cases = many_cases(2, Some(100));
    let (result, _, _) = run_gated(&engine, 2, &cases, &AtomicBool::new(false));
    let report = result.unwrap();
    let outcomes: Vec<&str> = report
        .runs
        .iter()
        .map(|r| r.record.turns[0].outcome.as_str())
        .collect();
    assert_eq!(outcomes, ["budget", "budget"]);
    assert_eq!(report.tokens, 55_000_001);
}

#[test]
fn an_interrupt_stops_launching_and_the_runs_in_flight_are_stopped() {
    let interrupt = AtomicBool::new(false);
    let engine = Gated::new(|gate, name, _| {
        if name == container(1) {
            gate.wait_for("the second run", |s| s.started.contains(&container(2)));
            gate.flag("ready");
            gate.wait_flag("set");
        } else {
            gate.wait_killed(name);
        }
    });
    let cases = many_cases(6, Some(100));
    let (result, _, _) = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_gated(&engine, 2, &cases, &interrupt));
        engine.wait_flag("ready");
        interrupt.store(true, Ordering::SeqCst);
        engine.flag("set");
        run.join().unwrap()
    });
    let report = result.unwrap();
    assert!(report.interrupted);
    assert_eq!(report.runs.len(), 2);
    assert_eq!(report.not_run.len(), 4);
    assert!(
        report
            .not_run
            .iter()
            .all(|l| l.ends_with("not run (interrupted)"))
    );
    assert_eq!(engine.state.lock().unwrap().started.len(), 2);
}

// Regression tests for --jobs from the independent verification (S1-S9).
struct FailSink {
    inner: Sink,
    fail_on: usize,
}
impl RecordSink for FailSink {
    fn store(&self, record: &RunRecord) -> Result<(), String> {
        if self.inner.0.lock().unwrap().len() + 1 == self.fail_on {
            return Err("disk full".into());
        }
        self.inner.store(record)
    }
}

#[allow(clippy::too_many_arguments)]
fn run_custom(
    engine: &Gated,
    jobs: u32,
    cases: &[Case],
    ws: &Ws,
    sink: &(dyn RecordSink + Sync),
    interrupt: &AtomicBool,
) -> (Result<RealReport, RealError>, String) {
    let token = Secret::new(TOKEN);
    let request = RealRequest {
        cases,
        only: &[],
        repeat: 1,
        options: RunOptions::default(),
        token: &token,
        run_id: "r",
        price_micro_usd_per_mtok: 3_000_000,
        timing: quick(),
        jobs,
        interrupt,
    };
    let mut tty = Tty {
        available: true,
        answer: true,
        asked: vec![],
    };
    let mut out = Vec::new();
    let result = run_real(
        RealPorts {
            workspace: ws,
            engine,
            provider: &Provider,
            sink,
            terminal: &mut tty,
        },
        &request,
        &mut out,
    );
    (result, String::from_utf8_lossy(&out).into_owned())
}

/// Runs `f` on a thread and fails when it does not return within 20 s (a deadlock).
fn no_hang<T: Send>(f: impl FnOnce() -> T + Send) -> std::thread::Result<T> {
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let h = scope.spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let _ = tx.send(());
            r
        });
        rx.recv_timeout(Duration::from_secs(20))
            .expect("DEADLOCK: run_real did not return");
        h.join().unwrap()
    })
}

#[test]
fn probe_panicking_worker_does_not_hang_and_inflight_is_waited() {
    let engine = Gated::new(|gate, name, output| {
        if name == container(2) {
            gate.wait_for("c1 started", |s| s.started.contains(&container(1)));
            panic!("boom");
        }
        if name == container(1) {
            gate.wait_for("c2 started", |s| s.started.contains(&container(2)));
            std::thread::sleep(Duration::from_millis(50));
        }
        output("u a m 10 0");
    });
    let cases = many_cases(3, Some(100));
    let (b, s) = jobs_world();
    let r = no_hang(|| run_custom(&engine, 2, &cases, &b, &s, &AtomicBool::new(false)));
    // either an Err result or a propagated panic is acceptable; a hang is not
    if let Ok((res, _)) = &r {
        assert!(res.is_err());
    }
    let st = engine.state.lock().unwrap();
    for n in st.started.iter().filter(|n| **n != container(2)) {
        assert!(st.finished.contains(n), "{n} still in flight at return");
    }
}

#[test]
fn probe_sink_error_stops_launching_and_waits_for_inflight() {
    let engine = Gated::new(|gate, name, output| {
        if name == container(1) {
            gate.wait_for("c2 started", |s| s.started.contains(&container(2)));
            std::thread::sleep(Duration::from_millis(100));
        }
        output("u a m 10 0");
    });
    let cases = many_cases(4, Some(100));
    let (b, _) = jobs_world();
    let sink = FailSink {
        inner: Sink::default(),
        fail_on: 1,
    };
    let (res, _) =
        no_hang(|| run_custom(&engine, 2, &cases, &b, &sink, &AtomicBool::new(false))).unwrap();
    assert!(res.is_err());
    let st = engine.state.lock().unwrap();
    for n in &st.started {
        assert!(st.finished.contains(n), "{n} still in flight at return");
    }
    assert!(st.started.len() <= 4);
}

#[test]
fn probe_disk_failure_waits_for_inflight_and_returns_err() {
    let engine = Gated::new(|gate, _, output| {
        std::thread::sleep(Duration::from_millis(100));
        let _ = gate;
        output("u a m 10 0");
    });
    let cases = many_cases(2, Some(100));
    let mut b = Ws::new();
    b.low_after = Some(1);
    let s = Sink::default();
    let (res, out) =
        no_hang(|| run_custom(&engine, 2, &cases, &b, &s, &AtomicBool::new(false))).unwrap();
    let e = res.unwrap_err();
    assert!(e.0.contains("free disk"), "{e:?}");
    let st = engine.state.lock().unwrap();
    assert_eq!(st.started, [container(1)]);
    assert!(st.finished.contains(&container(1)));
    let _ = out;
}

#[test]
fn probe_overspending_run_blocks_launch_and_budget_skip_when_alone() {
    // budgets 10M x4 = 40M plan. jobs 2: run1 spends 40M, run2 3M. run3: while run2 in flight
    // 40+10+10>50 must wait; after run2: 43+10>50 -> not run (budget); same for 4.
    let engine = Gated::new(|gate, name, output| match name {
        n if n == container(1) => {
            output("u a m 40000000 0");
            gate.flag("one");
        }
        n if n == container(2) => {
            gate.wait_flag("one");
            std::thread::sleep(Duration::from_millis(80));
            output("u b m 3000000 0");
        }
        _ => output("u c m 1 0"),
    });
    let cases = many_cases(4, Some(10_000_000)); // 4 runs, 40M plan
    let (b, s) = jobs_world();
    let (res, _) =
        no_hang(|| run_custom(&engine, 2, &cases, &b, &s, &AtomicBool::new(false))).unwrap();
    let r = res.unwrap();
    let st = engine.state.lock().unwrap();
    let mut started = st.started.clone();
    started.sort();
    assert_eq!(started, [container(1), container(2)]);
    assert_eq!(r.runs.len(), 2);
    assert_eq!(r.not_run, ["c3: not run (budget)", "c4: not run (budget)"]);
    assert_eq!(r.tokens, 43_000_000);
}

#[test]
fn probe_finished_tokens_are_not_double_counted_against_the_cap() {
    // 4 runs x 12M in two streams of different ids = 48M total, under the 50M cap.
    for jobs in [1u32, 2, 4] {
        let engine = Gated::new(|_, _, output| {
            output("u a m 6000000 0");
            output("u b m 6000000 0");
        });
        let cases = many_cases(4, Some(12_000_000));
        let (b, s) = jobs_world();
        let (res, _) =
            no_hang(|| run_custom(&engine, jobs, &cases, &b, &s, &AtomicBool::new(false))).unwrap();
        let r = res.unwrap();
        let outcomes: Vec<_> = r
            .runs
            .iter()
            .map(|x| x.record.turns[0].outcome.clone())
            .collect();
        assert!(
            outcomes.iter().all(|o| o == "exited"),
            "jobs={jobs} {outcomes:?}"
        );
        assert_eq!(r.tokens, 48_000_000);
    }
}

#[test]
fn probe_budget_outcome_stops_new_launches_with_reason() {
    let engine = Gated::new(|gate, name, output| {
        if name == container(1) {
            output("u a m 60000000 0"); // over cap alone
            gate.wait_killed(name);
        } else if name == container(2) {
            gate.wait_for("c1 finished", |s| s.finished.contains(&container(1)));
            output("u b m 5 0");
        } else {
            output("u c m 5 0");
        }
    });
    let cases = many_cases(6, Some(100));
    let (b, s) = jobs_world();
    let (res, _) =
        no_hang(|| run_custom(&engine, 2, &cases, &b, &s, &AtomicBool::new(false))).unwrap();
    let r = res.unwrap();
    assert_eq!(r.runs.len(), 2);
    assert!(
        r.not_run.iter().all(|l| l.ends_with("not run (budget)")),
        "{:?}",
        r.not_run
    );
    assert_eq!(r.not_run.len(), 4);
}

#[test]
#[allow(clippy::many_single_char_names)]
fn probe_output_is_deterministic_and_equals_jobs_1_under_random_finish_order() {
    let body = |_: &Gated, name: &str, output: &mut dyn FnMut(&str)| {
        let n: u64 = name.rsplit('-').next().unwrap().parse().unwrap();
        std::thread::sleep(Duration::from_millis((7 - n % 7) * 3));
        output(&format!("u m{n} m {} 0", n * 100));
    };
    let cases = many_cases(5, Some(1000));
    let (b, s) = jobs_world();
    let (r1, o1) = run_custom(
        &Gated::new(body),
        1,
        &cases,
        &b,
        &s,
        &AtomicBool::new(false),
    );
    let r1 = r1.unwrap();
    for jobs in [2u32, 3, 8] {
        let (b, s) = jobs_world();
        let (r, o) = no_hang(|| {
            run_custom(
                &Gated::new(body),
                jobs,
                &cases,
                &b,
                &s,
                &AtomicBool::new(false),
            )
        })
        .unwrap();
        let r = r.unwrap();
        assert_eq!(o, o1, "jobs={jobs}");
        assert_eq!(tokens_of(&r), tokens_of(&r1));
        assert_eq!(r.tokens, r1.tokens);
        assert_eq!(r.not_run, r1.not_run);
    }
}
