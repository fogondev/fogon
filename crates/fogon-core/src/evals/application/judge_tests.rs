//! `judge_records` through its ports, with a fake engine, grader, workspace and terminal. Nothing
//! here spends tokens or needs Docker (AC 53).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use super::judge::{
    GraderReading, GraderWorkspace, JudgePorts, JudgeReport, JudgeRequest, ProseGrader,
    judge_records,
};
use super::{
    ClientSignal, ContainerEngine, EngineError, EngineStatus, ImageInfo, StopTiming, Terminal,
};
use crate::evals::domain::{
    AppliesTo, Check, CommentEffect, ContainerSpec, Criterion, CriterionKind, EVAL_TOKEN_CAP,
    Effects, Grader, Inputs, JudgmentGrader, Rubric, RunRecord, StreamEvent, Verdict,
};
use crate::metrics::domain::TokenCounts;
use crate::shared::domain::Secret;

const TOKEN: &str = "sk-ant-oat-the-secret";

#[derive(Default)]
struct Engine {
    scripts: Mutex<VecDeque<(Vec<String>, i32)>>,
    calls: Mutex<Vec<String>>,
    killed: Mutex<Vec<String>>,
}

impl Engine {
    fn with(scripts: Vec<(Vec<&str>, i32)>) -> Self {
        Self {
            scripts: Mutex::new(
                scripts
                    .into_iter()
                    .map(|(l, c)| (l.into_iter().map(str::to_owned).collect(), c))
                    .collect(),
            ),
            ..Self::default()
        }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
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
        _: Option<&Secret>,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, EngineError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("run {}", spec.name));
        let (lines, code) = self
            .scripts
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or((vec![], 0));
        for line in lines {
            if self.killed.lock().unwrap().contains(&spec.name) {
                return Ok(137);
            }
            output(&line);
        }
        Ok(if self.killed.lock().unwrap().contains(&spec.name) {
            137
        } else {
            code
        })
    }
    fn kill(&self, name: &str) {
        self.calls.lock().unwrap().push(format!("kill {name}"));
        self.killed.lock().unwrap().push(name.to_owned());
    }
    fn stop_client(&self, _: &str, _: ClientSignal) {}
}

/// Lines: `u <id> <in> <out>`, `T` a tool use, `A <v>,<v>` the answer (`p` or `f` per criterion),
/// `X <text>` a bad answer.
struct Grd;

impl ProseGrader for Grd {
    fn name(&self) -> &'static str {
        "claude"
    }
    fn grader_args(&self, prompt: &str, model: &str) -> Vec<String> {
        vec!["--grader".into(), prompt.into(), model.into()]
    }
    fn settings(&self) -> String {
        "{}".into()
    }
    fn parse_line(&self, line: &str) -> Option<StreamEvent> {
        let parts: Vec<&str> = line.split(' ').collect();
        match parts.as_slice() {
            ["u", id, input, output] => Some(StreamEvent::Usage {
                id: (*id).into(),
                model: "m".into(),
                tokens: TokenCounts {
                    input: input.parse().ok()?,
                    output: output.parse().ok()?,
                    cache_read: 0,
                    cache_write: 0,
                },
                calls: vec![],
            }),
            _ => Some(StreamEvent::Other),
        }
    }
    fn result_text(&self, _: &str) -> Option<String> {
        None
    }
    fn read(&self, lines: &[String], asked: &[&str]) -> GraderReading {
        let tool_uses = u32::try_from(lines.iter().filter(|l| *l == "T").count()).unwrap();
        let verdicts = lines
            .iter()
            .find_map(|l| l.strip_prefix("A "))
            .ok_or_else(|| "no result".to_owned())
            .and_then(|a| {
                let list: Vec<(Verdict, String)> = a
                    .split(',')
                    .map(|v| {
                        (
                            if v == "p" {
                                Verdict::Pass
                            } else {
                                Verdict::Fail
                            },
                            format!("because {TOKEN}"),
                        )
                    })
                    .collect();
                if list.len() == asked.len() {
                    Ok(list)
                } else {
                    Err("invalid answer".to_owned())
                }
            });
        GraderReading {
            verdicts,
            tool_uses,
        }
    }
}

#[derive(Default)]
struct Ws {
    made: AtomicU32,
    removed: AtomicU32,
}

impl GraderWorkspace for Ws {
    type Handle = u32;
    fn make(&self, call: u32, _: &str) -> Result<u32, String> {
        self.made.fetch_add(1, Ordering::SeqCst);
        Ok(call)
    }
    fn container_spec(
        &self,
        _: &u32,
        name: &str,
        args: &[String],
    ) -> Result<ContainerSpec, String> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        ContainerSpec::new(name, "fogon-eval:t", (1000, 1000), "/run/root", &args)
            .map_err(|e| e.to_string())
    }
    fn root_bytes(&self, _: &u32) -> u64 {
        0
    }
    fn remove(&self, _: u32) {
        self.removed.fetch_add(1, Ordering::SeqCst);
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
        unreachable!()
    }
    fn confirm(&mut self, question: &str) -> std::io::Result<bool> {
        self.asked.push(question.to_owned());
        Ok(self.answer)
    }
}

fn rubric() -> Rubric {
    Rubric {
        version: 2,
        changelog: vec![],
        grader: Some(Grader {
            provider: "claude-code".into(),
            model: "claude-sonnet-5-5".into(),
        }),
        criteria: vec![
            Criterion {
                id: "len".into(),
                applies_to: AppliesTo::default(),
                kind: CriterionKind::Check(Check::NoLocalPaths),
            },
            Criterion::judge(
                "clear".into(),
                AppliesTo {
                    kinds: Some(vec!["handoff".into()]),
                    addressed_to_human: None,
                },
                "Clear?".into(),
                Some("Yes.".into()),
            )
            .unwrap(),
            Criterion::judge(
                "reasoned".into(),
                AppliesTo::default(),
                "Why?".into(),
                Some("Because.".into()),
            )
            .unwrap(),
        ],
    }
}

fn record(bodies: &[&str]) -> RunRecord {
    RunRecord {
        version: 1,
        case: "c".into(),
        label: None,
        inputs: Inputs {
            case_blob: "b".into(),
            fixture_tree: "t".into(),
            brief_version: 1,
            rubric_version: 2,
            roles: BTreeMap::new(),
            workflow: "w".into(),
            runner: "claude".into(),
            provider: None,
            provider_version: None,
            model: None,
            image: Some("sha256:x".into()),
        },
        turns: vec![],
        effects: Effects {
            status_changes: vec![],
            final_status: "s".into(),
            assignee: None,
            comments: bodies
                .iter()
                .map(|b| CommentEffect {
                    author: "a".into(),
                    parent: None,
                    body: (*b).into(),
                })
                .collect(),
            metadata: BTreeMap::new(),
            created_issues: vec![],
            prs: vec![],
            branches: BTreeMap::new(),
            unsupported_calls: vec![],
            collect_error: None,
        },
        judgments: vec![],
    }
}

const HANDOFF: &str = "```yaml\nfogon: handoff\nto: [x]\n```\nbody";

struct World {
    engine: Engine,
    ws: Ws,
    tty: Tty,
    interrupt: AtomicBool,
    out: Vec<u8>,
}

impl World {
    fn new(engine: Engine) -> Self {
        Self {
            engine,
            ws: Ws::default(),
            tty: Tty {
                available: true,
                answer: true,
                asked: vec![],
            },
            interrupt: AtomicBool::new(false),
            out: vec![],
        }
    }
    fn run(&mut self, records: &[(String, RunRecord)]) -> Result<JudgeReport, super::JudgeError> {
        let token = Secret::new(TOKEN.to_owned());
        let counter = AtomicU32::new(0);
        let nonce = || format!("nonce-{}", counter.fetch_add(1, Ordering::SeqCst));
        let rubric = rubric();
        let request = JudgeRequest {
            records,
            rubric: &rubric,
            template: "{criteria}|{nonce}|{message}",
            grader: JudgmentGrader {
                provider: "claude-code".into(),
                model: "claude-sonnet-5-5".into(),
                cli_version: "2.1.332".into(),
                image: "sha256:x".into(),
            },
            token: &token,
            run_id: "r1",
            price_micro_usd_per_mtok: 15_000_000,
            timing: StopTiming::default(),
            interrupt: &self.interrupt,
            nonce: &nonce,
            call_limit: Duration::from_secs(30),
        };
        judge_records(
            JudgePorts {
                workspace: &self.ws,
                engine: &self.engine,
                grader: &Grd,
                terminal: &mut self.tty,
            },
            &request,
            &mut self.out,
        )
    }
    fn output(&self) -> String {
        String::from_utf8(self.out.clone()).unwrap()
    }
}

fn one(bodies: &[&str]) -> Vec<(String, RunRecord)> {
    vec![("r".into(), record(bodies))]
}

#[test]
fn a_valid_answer_stores_verdicts_with_provenance_and_redacts_the_reason() {
    let mut world = World::new(Engine::with(vec![(vec!["u m1 100 50", "A p,f"], 0)]));
    let report = world.run(&one(&[HANDOFF])).unwrap();
    let judgments = &report.judged[0].1.judgments;
    assert_eq!(judgments.len(), 2);
    assert_eq!(
        (judgments[0].criterion.as_str(), judgments[0].verdict),
        ("clear", Verdict::Pass)
    );
    assert_eq!(judgments[1].verdict, Verdict::Fail);
    assert_eq!(judgments[0].reason, "because [redacted]");
    assert_eq!(
        (
            judgments[0].rubric_version,
            judgments[0].grader_prompt_version
        ),
        (2, 1)
    );
    assert_eq!(judgments[0].grader.cli_version, "2.1.332");
    assert_eq!(judgments[0].usage[0].input, 100);
    assert_eq!((report.calls, report.ungraded, report.tokens), (1, 0, 150));
    assert!(
        world
            .output()
            .contains("call 1: 2 verdicts, 0 tool uses, 150 tokens (total 150)")
    );
    assert!(
        world
            .output()
            .contains("plan: 1 grader calls on 1 records, about 4600 tokens")
    );
    assert_eq!(world.engine.calls(), ["run fogon-eval-r1-g1"]);
    assert_eq!(
        (
            world.ws.made.load(Ordering::SeqCst),
            world.ws.removed.load(Ordering::SeqCst)
        ),
        (1, 1)
    );
    assert!(world.tty.asked[0].contains("Spend up to 4600 tokens"));
}

#[test]
fn a_message_no_criterion_applies_to_is_not_called() {
    let mut world = World::new(Engine::default());
    let report = world.run(&one(&[])).unwrap();
    assert_eq!(report.calls, 0);
    assert_eq!(world.tty.asked, Vec::<String>::new());
}

#[test]
fn a_tool_use_a_bad_answer_and_a_failed_exit_are_ungraded() {
    for (lines, code, reason) in [
        (vec!["T", "A p,p"], 0, "tool use"),
        (vec!["A p"], 0, "invalid answer"),
        (vec!["A p,p"], 1, "exit code 1"),
        (vec![], 0, "no result"),
    ] {
        let mut world = World::new(Engine::with(vec![(lines, code)]));
        let report = world.run(&one(&[HANDOFF])).unwrap();
        let judgments = &report.judged[0].1.judgments;
        assert!(
            judgments
                .iter()
                .all(|j| j.verdict == Verdict::Ungraded && j.reason == reason),
            "{reason}: {judgments:?}"
        );
        assert_eq!(report.ungraded, 2);
    }
}

#[test]
fn a_long_message_is_not_called() {
    let long = "x".repeat(32_769);
    let mut world = World::new(Engine::default());
    let report = world.run(&one(&[&long])).unwrap();
    assert_eq!(report.calls, 0);
    assert_eq!(world.engine.calls(), Vec::<String>::new());
    assert!(
        report.judged[0]
            .1
            .judgments
            .iter()
            .all(|j| j.reason == "message too long")
    );
}

#[test]
fn a_message_holding_the_nonce_is_not_called() {
    let mut world = World::new(Engine::default());
    let report = world.run(&one(&["says nonce-0 here"])).unwrap();
    assert_eq!(report.calls, 0);
    assert!(
        report.judged[0]
            .1
            .judgments
            .iter()
            .all(|j| j.reason == "message contains the delimiter")
    );
}

#[test]
fn nothing_runs_without_a_terminal_or_a_yes() {
    let mut world = World::new(Engine::default());
    world.tty.available = false;
    assert!(
        world
            .run(&one(&[HANDOFF]))
            .unwrap_err()
            .0
            .contains("interactive terminal")
    );
    let mut world = World::new(Engine::default());
    world.tty.answer = false;
    assert_eq!(
        world.run(&one(&[HANDOFF])).unwrap_err().0,
        "not confirmed: nothing was run"
    );
    assert!(world.engine.calls().is_empty() && world.ws.made.load(Ordering::SeqCst) == 0);
}

#[test]
fn a_plan_over_the_cap_is_refused_before_the_question() {
    let mut world = World::new(Engine::default());
    let many: Vec<(String, RunRecord)> = (0..13_000)
        .map(|i| (format!("r{i}"), record(&[HANDOFF])))
        .collect();
    let error = world.run(&many).unwrap_err();
    assert!(
        error.0.contains(&format!("over the {EVAL_TOKEN_CAP} cap")),
        "{}",
        error.0
    );
    assert_eq!(world.tty.asked, Vec::<String>::new());
}

#[test]
fn crossing_the_cap_kills_the_call_and_the_rest_are_not_run() {
    let big = format!("u m1 {EVAL_TOKEN_CAP} 0");
    let mut world = World::new(Engine::with(vec![(vec![&big, "A p,p"], 0)]));
    let report = world.run(&one(&[HANDOFF, HANDOFF])).unwrap();
    assert!(
        world
            .engine
            .calls()
            .contains(&"kill fogon-eval-r1-g1".to_owned())
    );
    assert_eq!(report.calls, 1);
    let judgments = &report.judged[0].1.judgments;
    assert_eq!(judgments[0].reason, "budget");
    assert!(
        judgments[2..]
            .iter()
            .all(|j| j.reason == "not run (budget)")
    );
}

#[test]
fn a_refused_container_stops_the_remaining_calls() {
    let mut world = World::new(Engine::with(vec![(vec![], 3)]));
    let report = world.run(&one(&[HANDOFF, HANDOFF])).unwrap();
    let judgments = &report.judged[0].1.judgments;
    assert_eq!(judgments[0].reason, "container refused");
    assert!(
        judgments[2..]
            .iter()
            .all(|j| j.reason == "not run (stopped after a refused call)")
    );
    assert_eq!(world.engine.calls().len(), 1);
}

#[test]
fn an_interrupt_before_a_call_runs_nothing_more() {
    let mut world = World::new(Engine::default());
    world.interrupt.store(true, Ordering::SeqCst);
    let report = world.run(&one(&[HANDOFF])).unwrap();
    assert!(report.interrupted);
    assert_eq!(world.engine.calls(), Vec::<String>::new());
    assert!(
        report.judged[0]
            .1
            .judgments
            .iter()
            .all(|j| j.reason == "not run (interrupted)")
    );
}
