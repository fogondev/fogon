//! `run_real` through its ports, with a fake engine, provider, workspace and terminal. Nothing here
//! spends tokens or needs Docker (AC 41).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::real::{
    AgentInputs, AgentProvider, MIN_FREE_BYTES, RealError, RealPorts, RealReport, RealRequest,
    RealWorkspace, RunSide, StopTiming, run_real,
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
    roles: BTreeMap<String, String>,
    message: String,
    /// The model of the role under test on this side (`defaults.model` of its `ROLE.md`).
    model: Option<String>,
    image: String,
    without_image: bool,
    free: u64,
    disk: AtomicU64,
    materialized: Counter,
}

impl Ws {
    fn new(roles: &[(&str, &str)]) -> Self {
        Self {
            roles: roles
                .iter()
                .map(|(r, t)| ((*r).into(), (*t).into()))
                .collect(),
            message: "step: in_dev".into(),
            model: None,
            image: "image-1".into(),
            without_image: false,
            free: MIN_FREE_BYTES,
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
            roles: BTreeMap::new(),
            workflow: "w".into(),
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
    fn collect(&self, _: &u8, case: &Case) -> Result<Effects, String> {
        Ok(Effects {
            status_changes: vec![],
            final_status: case.issue.status.clone(),
            assignee: None,
            comments: vec![CommentEffect {
                author: case.role.clone(),
                parent: None,
                body: format!("the agent echoed {TOKEN}"),
            }],
            metadata: BTreeMap::new(),
            created_issues: vec![],
            prs: vec![],
            branches: BTreeMap::new(),
            unsupported_calls: vec![],
            collect_error: None,
        })
    }
    fn discard(&self, _: u8) {}
    fn keep(&self, _: u8) -> String {
        String::new()
    }
}

impl RealWorkspace for Ws {
    fn agent_inputs(&self, case: &Case) -> Result<AgentInputs, String> {
        Ok(AgentInputs {
            role: self.roles.get(&case.role).cloned().unwrap_or_default(),
            message: self.message.clone(),
            model: self.model.clone(),
        })
    }
    fn expected_inputs(&self, case: &Case) -> Result<Inputs, String> {
        Ok(self.inputs(case))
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
struct Sink(RefCell<Vec<RunRecord>>);

impl RecordSink for Sink {
    fn store(&self, record: &RunRecord) -> Result<(), String> {
        self.0.borrow_mut().push(record.clone());
        Ok(())
    }
}

fn case(id: &str, role: &str, budget: Option<u64>) -> Case {
    Case {
        version: 1,
        id: id.into(),
        description: "d".into(),
        role: role.into(),
        fixture: "f".into(),
        repository: "r".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
            title: "t".into(),
            description_file: "d.md".into(),
            status: "in_dev".into(),
            metadata: BTreeMap::new(),
            comments: vec![],
        },
        model: None,
        limits: Limits::default(),
        budget: Budget { tokens: budget },
        expect: Expectation::default(),
    }
}

struct World {
    base: Ws,
    cand: Ws,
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
    fn new(base: Ws, cand: Ws, engine: Engine) -> Self {
        Self {
            timing: StopTiming::default(),
            base,
            cand,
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

    fn run(
        &mut self,
        cases: &[Case],
        only: &[String],
        reuse: &[RunRecord],
    ) -> Result<RealReport, RealError> {
        let token = Secret::new(TOKEN);
        let request = RealRequest {
            cases,
            only,
            repeat: 1,
            reuse,
            options: RunOptions::default(),
            token: &token,
            run_id: "r",
            price_micro_usd_per_mtok: 3_000_000,
            timing: self.timing,
            interrupt: &self.interrupt,
        };
        let ports = RealPorts {
            baseline: &self.base,
            candidate: &self.cand,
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

/// A world where the CISO's text changed: only CISO cases are selected.
fn ciso_changed(engine: Engine) -> World {
    World::new(
        Ws::new(&[("ciso", "old"), ("developer", "same")]),
        Ws::new(&[("ciso", "new"), ("developer", "same")]),
        engine,
    )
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
fn a_change_to_one_role_plans_only_that_roles_cases() {
    let mut world = ciso_changed(Engine::default());
    let cases = [case("c1", "ciso", None), case("c2", "developer", None)];
    let report = world.run(&cases, &[], &[]).unwrap();
    let ran: Vec<_> = report
        .runs
        .iter()
        .map(|r| (r.record.case.as_str(), r.side))
        .collect();
    assert_eq!(ran, [("c1", RunSide::Baseline), ("c1", RunSide::Candidate)]);
    assert_eq!(report.skipped_unchanged.len(), 0);
    assert_eq!(report.runs[0].record.label.as_deref(), Some("baseline"));
}

#[test]
fn a_change_to_the_workflow_message_plans_every_case() {
    let mut world = ciso_changed(Engine::default());
    world.cand.message = "step: in_dev, preamble changed".into();
    let cases = [
        case("c1", "ciso", Some(1_000_000)),
        case("c2", "developer", Some(1_000_000)),
    ];
    assert_eq!(world.run(&cases, &[], &[]).unwrap().runs.len(), 4);
}

#[test]
fn identical_packs_have_nothing_to_evaluate_and_nothing_starts() {
    let same = || Ws::new(&[("ciso", "x")]);
    let mut world = World::new(same(), same(), Engine::default());
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert!(report.nothing_to_evaluate);
    assert!(
        world
            .output()
            .contains("nothing to evaluate: no case's inputs changed")
    );
    assert_eq!(world.engine.calls().len(), 0);
    assert_eq!(
        (world.base.materialized.get(), world.tty.asked.len()),
        (0, 0)
    );
}

#[test]
fn case_cannot_add_an_unchanged_case() {
    let mut world = ciso_changed(Engine::default());
    let cases = [case("c1", "ciso", None), case("c2", "developer", None)];
    let report = world.run(&cases, &["c2".to_owned()], &[]).unwrap();
    assert!(report.nothing_to_evaluate);
    assert_eq!(report.skipped_unchanged, ["c2"]);
    assert!(world.output().contains("skipped (unchanged): c2"));
    assert_eq!(world.engine.calls().len(), 0);
    let named = world.run(&cases, &["nope".to_owned()], &[]).unwrap_err();
    assert_eq!(named.0, "no such case: nope");
}

fn old_record(world: &World, case: &Case, image: Option<&str>) -> RunRecord {
    let mut inputs = world.base.inputs(case);
    inputs.runner = "claude".into();
    inputs.image = image.map(str::to_owned);
    let effects = world.base.collect(&1, case).unwrap();
    RunRecord {
        version: 1,
        case: case.id.clone(),
        label: Some("baseline".into()),
        inputs,
        turns: vec![],
        effects,
        judgments: vec![],
    }
}

#[test]
fn a_baseline_record_with_equal_inputs_is_reused_and_one_that_differs_is_not() {
    let cases = [case("c1", "ciso", None)];
    let mut world = ciso_changed(Engine::default());
    let same = old_record(&world, &cases[0], Some("image-1"));
    let report = world.run(&cases, &[], std::slice::from_ref(&same)).unwrap();
    assert_eq!(report.reused.as_slice(), std::slice::from_ref(&same));
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.runs[0].side, RunSide::Candidate);
    assert!(world.sink.0.borrow().contains(&same));

    // A different input field is not reused.
    let mut world = ciso_changed(Engine::default());
    let mut other_case = old_record(&world, &cases[0], Some("image-1"));
    other_case.inputs.case_blob = "edited".into();
    let report = world.run(&cases, &[], &[other_case]).unwrap();
    assert_eq!(report.reused.len(), 0);
    assert_eq!(report.runs.len(), 2);
}

#[test]
fn a_record_from_another_image_or_without_an_image_is_never_reused() {
    // AC 73 (S4): equal in every input except the image.
    let cases = [case("c1", "ciso", None)];
    for image in [Some("image-0"), None] {
        let mut world = ciso_changed(Engine::default());
        let stale = old_record(&world, &cases[0], image);
        let report = world.run(&cases, &[], &[stale]).unwrap();
        assert_eq!(report.reused.len(), 0, "{image:?}");
        assert_eq!(report.runs.len(), 2, "{image:?}");
    }
}

#[test]
fn a_record_without_an_image_is_not_reused_even_when_the_workspace_has_none_either() {
    // CISO B-2: the rule is the core's, not the workspace's.
    let cases = [case("c1", "ciso", None)];
    let mut world = ciso_changed(Engine::default());
    world.base.without_image = true;
    let bare = old_record(&world, &cases[0], None);
    assert_eq!(bare.inputs.image, None);
    let report = world.run(&cases, &[], &[bare]).unwrap();
    assert_eq!(report.reused.len(), 0);
    assert_eq!(report.runs.len(), 2);
}

#[test]
fn a_plan_over_the_cap_is_refused_before_the_question_and_before_anything_is_built() {
    let mut world = ciso_changed(Engine::default());
    // Three cases at 10,000,000 each, on two sides: 60,000,000.
    let cases = [
        case("c1", "ciso", Some(10_000_000)),
        case("c2", "ciso", Some(10_000_000)),
        case("c3", "ciso", Some(10_000_000)),
    ];
    let error = world.run(&cases, &[], &[]).unwrap_err();
    assert_eq!(
        error.0,
        "plan needs about 60000000 tokens, over the 50000000 cap: narrow it with --case or --reuse"
    );
    assert_eq!(world.tty.asked.len(), 0);
    assert_eq!(
        (world.base.materialized.get(), world.cand.materialized.get()),
        (0, 0)
    );
    assert_eq!(world.engine.calls().len(), 0);
    assert_eq!(EVAL_TOKEN_CAP, 50_000_000);
}

#[test]
fn a_case_without_a_budget_is_planned_at_what_real_runs_spend() {
    // D86: a real run spent about 195,000 tokens; a case with no budget is planned at twice that.
    assert_eq!(DEFAULT_CASE_BUDGET, 400_000);
    let mut world = ciso_changed(Engine::default());
    world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert!(
        world.tty.asked[0].starts_with("Spend up to 800000 tokens"),
        "{:?}",
        world.tty.asked
    );
}

#[test]
fn the_question_names_the_estimate_the_cap_and_the_runs() {
    let mut world = ciso_changed(Engine::default());
    world
        .run(&[case("c1", "ciso", Some(1_000_000))], &[], &[])
        .unwrap();
    assert_eq!(
        world.tty.asked,
        ["Spend up to 2000000 tokens (~$6.00 at API prices; cap 50000000) on 2 runs? [y/N]"]
    );
}

#[test]
fn without_a_terminal_or_a_yes_nothing_is_built() {
    let cases = [case("c1", "ciso", None)];
    let mut world = ciso_changed(Engine::default());
    world.tty.available = false;
    let error = world.run(&cases, &[], &[]).unwrap_err();
    assert_eq!(
        error.0,
        "eval run needs an interactive terminal to confirm spending"
    );
    let mut world = ciso_changed(Engine::default());
    world.tty.answer = false;
    assert!(world.run(&cases, &[], &[]).is_err());
    assert_eq!(
        world.base.materialized.get() + world.cand.materialized.get(),
        0
    );
    assert_eq!(world.engine.calls().len(), 0);
    assert_eq!(world.tty.asked.len(), 1);
}

#[test]
fn too_little_disk_refuses_before_a_run_is_built() {
    let mut world = ciso_changed(Engine::default());
    world.base.free = MIN_FREE_BYTES - 1;
    assert!(world.run(&[case("c1", "ciso", None)], &[], &[]).is_err());
    assert_eq!(world.base.materialized.get(), 0);
}

#[test]
fn crossing_the_cap_kills_the_container_and_nothing_else_starts() {
    let baseline = script(
        &[
            "u a m 20000000 0",
            "u a m 20000000 0",   // the same message again: counted once
            "u a m 5 0",          // a forged lower usage: the total does not drop
            "u sub m 10000000 0", // a subagent's message: counted
            "r 35000000",         // a result total above the live sum: kept
        ],
        0,
    );
    let candidate = script(
        &[
            "u b m 10000000 0",
            "u c m 6000000 0",
            "u d m 10 0",
            "u e m 10 0",
        ],
        0,
    );
    let mut world = ciso_changed(Engine::with(vec![baseline, candidate]));
    let cases = [case("c1", "ciso", Some(100)), case("c2", "ciso", Some(100))];
    let report = world.run(&cases, &[], &[]).unwrap();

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
    assert_eq!(
        report.not_run,
        [
            "c2 baseline: not run (budget)",
            "c2 candidate: not run (budget)"
        ]
    );
    assert_eq!(report.tokens, 51_000_000);
    assert!(world.engine.running.lock().unwrap().is_empty());
}

#[test]
fn a_run_that_would_pass_the_cap_by_its_budget_is_not_started() {
    let first = script(&["u a m 45000000 0"], 0);
    let mut world = ciso_changed(Engine::with(vec![first]));
    let cases = [
        case("c1", "ciso", Some(100)),
        case("c2", "ciso", Some(10_000_000)),
    ];
    let report = world.run(&cases, &[], &[]).unwrap();
    assert_eq!(report.runs.len(), 2);
    assert_eq!(
        report.not_run,
        [
            "c2 baseline: not run (budget)",
            "c2 candidate: not run (budget)"
        ]
    );
    assert_eq!(world.engine.calls().len(), 2);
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
    let mut world = ciso_changed(Engine::with(vec![refused]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "refused");
    assert_eq!(report.runs[0].record.turns[0].exit_code, Some(3));
    assert_eq!(report.tokens, 100);

    let mut crashed = script(&["u a m 70 0"], 0);
    crashed.fail = true;
    let mut world = ciso_changed(Engine::with(vec![crashed]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert_eq!(report.runs[0].record.turns[0].usage[0].input, 70);
    assert_eq!(report.runs[0].record.turns[0].exit_code, None);
    assert_eq!(report.runs.len(), 2);

    let mut silent = script(&["u a m 40 0"], 0);
    silent.silent = true;
    let mut world = ciso_changed(Engine::with(vec![silent]));
    let mut timed = case("c1", "ciso", None);
    timed.limits.timeout_seconds = 1;
    let report = world.run(&[timed], &[], &[]).unwrap();
    assert_eq!(report.runs[0].record.turns[0].outcome, "timeout");
    assert_eq!(report.tokens, 40);
}

#[test]
fn a_refused_container_records_the_finding_and_stops_the_invocation() {
    let refused = script(&["preflight: GH_TOKEN is set"], 3);
    let mut world = ciso_changed(Engine::with(vec![refused]));
    let cases = [
        case("c1", "ciso", Some(1_000_000)),
        case("c2", "ciso", Some(1_000_000)),
    ];
    let report = world.run(&cases, &[], &[]).unwrap();
    assert_eq!(report.runs.len(), 1);
    assert_eq!(
        report.runs[0].finding.as_deref(),
        Some("preflight: GH_TOKEN is set")
    );
    assert_eq!(report.not_run.len(), 3);
    assert!(report.not_run[0].ends_with("not run (stopped after a refused run)"));
}

#[test]
fn a_failed_turn_says_why_from_the_result_line_with_the_token_redacted() {
    // The confirmation run: exit 1, no tokens, and nothing said why.
    let result = format!("F authentication_failed: bad key {TOKEN}");
    let failed = script(&["starting", result.as_str()], 1);
    let mut world = ciso_changed(Engine::with(vec![failed]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![failed, clean]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![early, spent_then_failed, clean]));
    let cases = [case("c1", "ciso", Some(100)), case("c2", "ciso", Some(100))];
    let report = world.run(&cases, &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![failed]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    let reason = report.runs[0].record.turns[0].reason.as_deref().unwrap();
    assert!(reason.chars().count() <= 200, "{reason}");
    assert!(!reason.contains("sk-ant"), "{reason}");
}

#[test]
fn a_silent_container_is_killed_on_the_turns_own_clock_and_none_is_left_running() {
    let mut silent = script(&[], 0);
    silent.silent = true;
    let mut world = ciso_changed(Engine::with(vec![silent]));
    let mut case = case("c1", "ciso", None);
    case.limits.timeout_seconds = 1;
    let started = Instant::now();
    let report = world.run(&[case], &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![script(&["u a m 1 0", "panic"], 0)]));
    let cases = [case("c1", "ciso", None)];
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = world.run(&cases, &[], &[]);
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
    let mut world = ciso_changed(Engine::with(vec![
        script(&["not json", "still not", "u a m 1 0"], 0),
        script(&["u a m 1 0", &long, "u b m 5 0"], 0),
    ]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert_eq!(report.runs[0].unparsed, 2);
    assert_eq!(report.runs[1].record.turns[0].outcome, "crashed");
    assert_eq!(tokens_of(&report)[1], 1);
    assert!(world.engine.was_killed("fogon-eval-r-2"));
}

#[test]
fn a_run_root_over_its_limit_kills_the_container() {
    let mut world = ciso_changed(Engine::with(vec![script(&["u a m 1 0", "o"], 0)]));
    world
        .base
        .disk
        .store(MAX_RUN_ROOT_BYTES + 1, Ordering::SeqCst);
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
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
    let mut world = ciso_changed(engine);
    world.timing = quick();
    let cases = [case("c1", "ciso", Some(100))];
    let report = world.run(&cases, &[], &[]).unwrap();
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
    let mut world = ciso_changed(engine);
    world.timing = quick();
    let cases = [case("c1", "ciso", Some(100))];
    let report = world.run(&cases, &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![script(&[&long, &fits], 0)]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![flood]));
    world.timing = quick();
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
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
    let mut world = ciso_changed(Engine::with(vec![silent]));
    world.timing = quick();
    let flag = std::sync::Arc::clone(&world.interrupt);
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::SeqCst);
    });
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    setter.join().unwrap();
    assert!(report.interrupted);
    assert!(world.engine.was_killed("fogon-eval-r-1"));
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert_eq!(report.runs[0].finding.as_deref(), Some("interrupted"));
    assert_eq!(report.not_run, ["c1 candidate: not run (interrupted)"]);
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
    let mut world = ciso_changed(Engine::default());
    let cases = [
        case("c1", "ciso", Some(u64::MAX)),
        case("c2", "ciso", Some(10)),
    ];
    let error = world.run(&cases, &[], &[]).unwrap_err();
    assert_eq!(
        error.0,
        "plan needs about 18446744073709551615 tokens, over the 50000000 cap: narrow it with --case or --reuse"
    );
    assert_eq!(world.tty.asked.len(), 0);
    assert_eq!(world.base.materialized.get(), 0);
}

#[test]
fn a_silent_container_that_fills_the_disk_is_killed_before_its_timeout() {
    // AC 74 (S5): it prints nothing, the run root grows.
    let mut silent = script(&[], 0);
    silent.silent = true;
    let mut world = ciso_changed(Engine::with(vec![silent]));
    world.timing = quick();
    world
        .base
        .disk
        .store(MAX_RUN_ROOT_BYTES + 1, Ordering::SeqCst);
    let started = Instant::now();
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    // The case's own timeout is 1800 seconds.
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(report.runs[0].record.turns[0].outcome, "crashed");
    assert!(world.engine.was_killed("fogon-eval-r-1"));
}

#[test]
fn the_token_goes_only_to_the_engine_and_never_to_a_record_or_the_output() {
    let leak = format!("preflight: saw {TOKEN} in the environment");
    let mut world = ciso_changed(Engine::with(vec![
        script(&["u a m 1 0"], 0),
        script(&[&leak], 3),
    ]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert_eq!(
        *world.engine.tokens.lock().unwrap(),
        [Some(TOKEN.to_owned()), Some(TOKEN.to_owned())]
    );
    for spec in world.engine.specs.lock().unwrap().iter() {
        assert!(spec.with_token);
        let shown = format!("{spec:?}");
        assert!(!shown.contains(TOKEN));
    }
    let stored = format!("{:?}", world.sink.0.borrow());
    assert!(!stored.contains(TOKEN));
    assert!(stored.contains("the agent echoed [redacted]"));
    assert!(!world.output().contains(TOKEN));
    assert_eq!(
        report.runs[1].finding.as_deref(),
        Some("preflight: saw [redacted] in the environment")
    );
}

fn with_models(base: &str, cand: &str, engine: Engine) -> World {
    let mut world = ciso_changed(engine);
    world.base.model = Some(base.into());
    world.cand.model = Some(cand.into());
    world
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
fn each_side_runs_the_role_on_its_own_model() {
    let mut world = with_models("sonnet", "opus", Engine::default());
    world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    let mut seen = models_of(&world);
    seen.sort();
    assert_eq!(seen, [Some("opus".to_owned()), Some("sonnet".to_owned())]);
}

#[test]
fn a_role_without_a_model_passes_no_model_flag() {
    let mut world = ciso_changed(Engine::default());
    world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    assert_eq!(models_of(&world), [None, None]);
}

#[test]
fn a_baseline_record_made_on_another_model_is_not_reused() {
    let cases = [case("c1", "ciso", None)];
    let mut world = with_models("sonnet", "opus", Engine::default());
    let same = old_record(&world, &cases[0], Some("image-1"));
    let report = world.run(&cases, &[], std::slice::from_ref(&same)).unwrap();
    assert_eq!(report.reused.len(), 1);

    let mut world = with_models("sonnet", "opus", Engine::default());
    let mut other = old_record(&world, &cases[0], Some("image-1"));
    other.inputs.model = Some("opus".into());
    let report = world.run(&cases, &[], &[other]).unwrap();
    assert_eq!(report.reused.len(), 0);
    assert_eq!(report.runs.len(), 2);
}

#[test]
fn a_real_run_records_how_the_agent_worked() {
    let mut world = ciso_changed(Engine::with(vec![script(
        &[
            "u a m 100 0",
            "c t1 Read",
            "c t2 Bash: fogon handoff",
            "c t2 Bash: fogon handoff", // the same call again: kept once
            "r 100 9",
        ],
        0,
    )]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    let turn = &report.runs[0].record.turns[0];
    assert_eq!(turn.num_turns, Some(9));
    assert_eq!(turn.tool_calls, ["Read", "Bash: fogon handoff"]);
    assert_eq!(turn.tool_calls_omitted, 0);
}

#[test]
fn a_run_without_a_result_line_has_no_turns_and_no_calls() {
    let mut world = ciso_changed(Engine::with(vec![script(&["u a m 100 0"], 0)]));
    let report = world.run(&[case("c1", "ciso", None)], &[], &[]).unwrap();
    let turn = &report.runs[0].record.turns[0];
    assert_eq!((turn.num_turns, turn.tool_calls.len()), (None, 0));
}
