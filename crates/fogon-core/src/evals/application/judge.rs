//! `judge_records`: the rubric's `judge` criteria graded by the pinned model on real-run records
//! (FOGO-59 Part F, FOGO-65). It plans the calls, asks before spending, runs each call in the eval
//! container through the same stream as an agent turn, and stores strict answers or `ungraded`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use super::real::{StopTiming, StreamJob, Streamed, stream_container};
use super::{ContainerEngine, Terminal};
use crate::evals::domain::{
    Asked, ContainerSpec, Criterion, CriterionKind, EVAL_TOKEN_CAP, GRADER_PROMPT_VERSION,
    Judgment, JudgmentGrader, MAX_MESSAGE_CHARS, RunRecord, StreamEvent, TurnMeter, UsageEntry,
    Verdict, call_estimate, clean_reason, criterion_applies, printable, render_prompt,
};
use crate::shared::domain::Secret;

/// The longest a grader call may run.
pub const GRADER_CALL_SECONDS: u64 = 120;

/// What the grader's stream said, read by the provider's adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraderReading {
    /// The verdicts in the asked order, or why the call is `ungraded`.
    pub verdicts: Result<Vec<(Verdict, String)>, String>,
    /// Content blocks of the stream that were a tool call or a tool result.
    pub tool_uses: u32,
}

/// A provider's CLI as a grader: it can only answer (F4).
pub trait ProseGrader {
    /// The provider as the metrics name it (`claude`).
    fn name(&self) -> &str;
    /// The arguments after the image's entrypoint, `--grader` first.
    fn grader_args(&self, prompt: &str, model: &str) -> Vec<String>;
    /// The exact bytes of the grader's `settings.json`.
    fn settings(&self) -> String;
    /// One line of the stream.
    fn parse_line(&self, line: &str) -> Option<StreamEvent>;
    /// The text of the stream's final result line.
    fn result_text(&self, line: &str) -> Option<String>;
    /// Reads the whole stream against the asked criteria, strictly.
    fn read(&self, lines: &[String], asked: &[&str]) -> GraderReading;
}

/// The directory a grader call is mounted with, and its container.
pub trait GraderWorkspace: Sync {
    /// One call's directory.
    type Handle: Sync;

    /// Makes the directory with only the grader's settings in it.
    ///
    /// # Errors
    /// A one-line reason.
    fn make(&self, call: u32, settings: &str) -> Result<Self::Handle, String>;

    /// The `docker run` of the call.
    ///
    /// # Errors
    /// A one-line reason when the spec is refused.
    fn container_spec(
        &self,
        handle: &Self::Handle,
        name: &str,
        args: &[String],
    ) -> Result<ContainerSpec, String>;

    /// Bytes the directory holds now; callable from two threads.
    fn root_bytes(&self, handle: &Self::Handle) -> u64;

    /// Removes the directory.
    fn remove(&self, handle: Self::Handle);
}

/// What `judge_records` is asked.
pub struct JudgeRequest<'a> {
    /// The records to judge, with the name their copy is stored under.
    pub records: &'a [(String, RunRecord)],
    /// The rubric (with a grader and at least one `judge` criterion).
    pub rubric: &'a crate::evals::domain::Rubric,
    /// The grader prompt template.
    pub template: &'a str,
    /// Who grades: provider, model, CLI version and image of the run.
    pub grader: JudgmentGrader,
    /// The token the container's client gets.
    pub token: &'a Secret,
    /// Names the containers: `fogon-eval-<run id>-g<n>`.
    pub run_id: &'a str,
    /// Price per million tokens, in micro-USD, for the question.
    pub price_micro_usd_per_mtok: u64,
    /// The kill escalation and watchdog clock.
    pub timing: StopTiming,
    /// The caller's stop request.
    pub interrupt: &'a AtomicBool,
    /// A fresh nonce for each call.
    pub nonce: &'a dyn Fn() -> String,
    /// The per-call limit.
    pub call_limit: Duration,
}

/// What `judge_records` talks to.
pub struct JudgePorts<'a, W, E, G> {
    /// The grader's directories.
    pub workspace: &'a W,
    /// The engine.
    pub engine: &'a E,
    /// The provider.
    pub grader: &'a G,
    /// The person at the terminal.
    pub terminal: &'a mut dyn Terminal,
}

/// Why the invocation did not run (exit code 2).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct JudgeError(pub String);

/// What an invocation did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JudgeReport {
    /// The records with their judgments, in the order given.
    pub judged: Vec<(String, RunRecord)>,
    /// Grader calls made.
    pub calls: u32,
    /// Judgments that are `ungraded`.
    pub ungraded: u32,
    /// Tokens spent.
    pub tokens: u64,
    /// The invocation was stopped by `JudgeRequest::interrupt`.
    pub interrupted: bool,
}

struct Call {
    record: usize,
    message: usize,
    criteria: Vec<usize>,
    nonce: String,
    skip: Option<&'static str>,
}

fn plan(request: &JudgeRequest<'_>) -> Vec<Call> {
    let judges: Vec<(usize, &Criterion)> = request
        .rubric
        .criteria
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.kind, CriterionKind::Judge { .. }))
        .collect();
    let mut calls = Vec::new();
    for (record, (_, run)) in request.records.iter().enumerate() {
        for (message, comment) in run.effects.comments.iter().enumerate() {
            let criteria: Vec<usize> = judges
                .iter()
                .filter(|(_, c)| criterion_applies(c, &run.effects, message))
                .map(|(i, _)| *i)
                .collect();
            if criteria.is_empty() {
                continue;
            }
            let nonce = (request.nonce)();
            let skip = if comment.body.chars().count() > MAX_MESSAGE_CHARS {
                Some("message too long")
            } else if comment.body.contains(&nonce) {
                Some("message contains the delimiter")
            } else {
                None
            };
            calls.push(Call {
                record,
                message,
                criteria,
                nonce,
                skip,
            });
        }
    }
    calls
}

/// A call as the judgments of its criteria are stored.
struct Numbered<'a> {
    request: &'a JudgeRequest<'a>,
    call: &'a Call,
    number: u32,
}

impl Numbered<'_> {
    fn judgment(
        &self,
        criterion: usize,
        verdict: (Verdict, String),
        usage: &[UsageEntry],
    ) -> Judgment {
        Judgment {
            message: self.call.message,
            criterion: self.request.rubric.criteria[criterion].id.clone(),
            verdict: verdict.0,
            reason: verdict.1,
            grader: self.request.grader.clone(),
            rubric_version: self.request.rubric.version,
            grader_prompt_version: GRADER_PROMPT_VERSION,
            call: self.number,
            usage: usage.to_vec(),
        }
    }

    /// Stores the call's judgments on its record.
    fn store(
        &self,
        report: &mut JudgeReport,
        verdicts: Vec<(Verdict, String)>,
        usage: &[UsageEntry],
    ) {
        for (criterion, verdict) in self.call.criteria.iter().zip(verdicts) {
            let judgment = self.judgment(*criterion, verdict, usage);
            report.judged[self.call.record].1.judgments.push(judgment);
        }
    }
}

/// Shows the plan and asks, once, for the whole spending.
fn confirm(
    terminal: &mut dyn Terminal,
    request: &JudgeRequest<'_>,
    runnable: usize,
    estimate: u64,
) -> Result<(), JudgeError> {
    if !terminal.available() {
        return Err(JudgeError(
            "eval grade --judge needs an interactive terminal to confirm spending".to_owned(),
        ));
    }
    let micro = u128::from(estimate) * u128::from(request.price_micro_usd_per_mtok) / 1_000_000;
    let question = format!(
        "Spend up to {estimate} tokens (~${}.{:02} at API prices; cap {EVAL_TOKEN_CAP}) on {runnable} grader calls? [y/N]",
        micro / 1_000_000,
        micro % 1_000_000 / 10_000,
    );
    match terminal.confirm(&question) {
        Ok(true) => Ok(()),
        Ok(false) => Err(JudgeError("not confirmed: nothing was run".to_owned())),
        Err(error) => Err(JudgeError(format!(
            "cannot read the answer: {}",
            error.kind()
        ))),
    }
}

/// Plans, asks and runs. Progress goes to `out`.
///
/// # Errors
/// [`JudgeError`] when the invocation is refused before spending (plan over the cap, no terminal,
/// a "no" answer) or a workspace cannot be made.
pub fn judge_records<W, E, G>(
    ports: JudgePorts<'_, W, E, G>,
    request: &JudgeRequest<'_>,
    out: &mut dyn Write,
) -> Result<JudgeReport, JudgeError>
where
    W: GraderWorkspace,
    E: ContainerEngine + Sync,
    G: ProseGrader,
{
    let JudgePorts {
        workspace,
        engine,
        grader,
        terminal,
    } = ports;
    let calls = plan(request);
    let runnable: Vec<&Call> = calls.iter().filter(|c| c.skip.is_none()).collect();
    let estimate = runnable.iter().fold(0u64, |sum, c| {
        sum.saturating_add(call_estimate(c.criteria.len()))
    });
    if estimate > EVAL_TOKEN_CAP {
        return Err(JudgeError(format!(
            "plan needs about {estimate} tokens, over the {EVAL_TOKEN_CAP} cap: judge fewer records"
        )));
    }
    let _ = writeln!(
        out,
        "plan: {} grader calls on {} records, about {estimate} tokens",
        runnable.len(),
        request.records.len()
    );
    if !runnable.is_empty() {
        confirm(terminal, request, runnable.len(), estimate)?;
    }
    let mut report = JudgeReport {
        judged: request.records.to_vec(),
        ..JudgeReport::default()
    };
    let mut stopped: Option<&str> = None;
    let mut number = 0u32;
    for call in &calls {
        number += 1;
        let at = Numbered {
            request,
            call,
            number,
        };
        let not_run = if let Some(reason) = call.skip {
            Some(reason)
        } else if request.interrupt.load(Ordering::SeqCst) {
            report.interrupted = true;
            Some("not run (interrupted)")
        } else {
            stopped.or((report.tokens >= EVAL_TOKEN_CAP).then_some("not run (budget)"))
        };
        if let Some(reason) = not_run {
            at.store(&mut report, ungraded_all(call, reason), &[]);
            continue;
        }
        report.calls += 1;
        let done = run_call((workspace, engine, grader), &at, report.tokens)?;
        report.tokens = report.tokens.saturating_add(done.tokens);
        let _ = writeln!(
            out,
            "call {number}: {} verdicts, {} tool uses, {} tokens (total {})",
            done.verdicts.as_ref().map_or(0, Vec::len),
            done.tool_uses,
            done.tokens,
            report.tokens
        );
        report.interrupted |= done.interrupted;
        if done.refused {
            stopped = Some("not run (stopped after a refused call)");
        }
        at.store(&mut report, done.pairs(call.criteria.len()), &done.usage);
    }
    report.ungraded = report
        .judged
        .iter()
        .flat_map(|(_, r)| &r.judgments)
        .filter(|j| j.verdict == Verdict::Ungraded)
        .count()
        .try_into()
        .unwrap_or(u32::MAX);
    Ok(report)
}

fn ungraded_all(call: &Call, reason: &str) -> Vec<(Verdict, String)> {
    vec![(Verdict::Ungraded, reason.to_owned()); call.criteria.len()]
}

struct Done {
    verdicts: Result<Vec<(Verdict, String)>, String>,
    tool_uses: u32,
    tokens: u64,
    usage: Vec<crate::evals::domain::UsageEntry>,
    interrupted: bool,
    refused: bool,
}

impl Done {
    fn pairs(&self, n: usize) -> Vec<(Verdict, String)> {
        match &self.verdicts {
            Ok(list) => list.clone(),
            Err(reason) => vec![(Verdict::Ungraded, reason.clone()); n],
        }
    }
}

/// The criteria of a call as the prompt shows them.
fn asked_of<'a>(request: &'a JudgeRequest<'_>, call: &Call) -> Vec<Asked<'a>> {
    call.criteria
        .iter()
        .filter_map(|i| match &request.rubric.criteria[*i] {
            Criterion {
                id,
                kind:
                    CriterionKind::Judge {
                        question,
                        pass_when,
                    },
                ..
            } => Some(Asked {
                id,
                question,
                pass_when,
            }),
            Criterion { .. } => None,
        })
        .collect()
}

/// Why a stream that ended is `ungraded` whatever it said, when it is.
fn failure_of(streamed: &Streamed) -> Option<String> {
    match streamed.result {
        _ if streamed.stops.over_cap => Some("budget".to_owned()),
        _ if streamed.timed_out => Some("timeout".to_owned()),
        _ if streamed.interrupted => Some("interrupted".to_owned()),
        _ if streamed.stops.oversize || streamed.stops.disk => Some("stream refused".to_owned()),
        Ok(3) => Some("container refused".to_owned()),
        Ok(0) => None,
        Ok(code) => Some(format!("exit code {code}")),
        Err(_) => Some("container failed".to_owned()),
    }
}

fn run_call<W, E, G>(
    (workspace, engine, grader): (&W, &E, &G),
    at: &Numbered<'_>,
    spent_before: u64,
) -> Result<Done, JudgeError>
where
    W: GraderWorkspace,
    E: ContainerEngine + Sync,
    G: ProseGrader,
{
    let (request, call, number) = (at.request, at.call, at.number);
    let asked = asked_of(request, call);
    let ids: Vec<&str> = asked.iter().map(|a| a.id).collect();
    let body = &request.records[call.record].1.effects.comments[call.message].body;
    let prompt = render_prompt(request.template, &asked, &call.nonce, body);
    let model = request.grader.model.as_str();
    let args = grader.grader_args(&prompt, model);
    let handle = workspace
        .make(number, &grader.settings())
        .map_err(JudgeError)?;
    let name = format!("fogon-eval-{}-g{number}", request.run_id);
    let spec = workspace
        .container_spec(&handle, &name, &args)
        .map(ContainerSpec::with_token);
    let spec = match spec {
        Ok(spec) => spec,
        Err(reason) => {
            workspace.remove(handle);
            return Err(JudgeError(reason));
        }
    };
    let mut meter = TurnMeter::new(grader.name());
    let mut lines: Vec<String> = Vec::new();
    let root_bytes = || workspace.root_bytes(&handle);
    let streamed = stream_container(
        &StreamJob {
            engine,
            name: &name,
            token: request.token,
            limit: request.call_limit,
            timing: request.timing,
            interrupt: request.interrupt,
            counted: &AtomicU64::new(spent_before),
            root_bytes: &root_bytes,
            parse_line: &|line| grader.parse_line(line),
            result_text: &|line| grader.result_text(line),
        },
        &spec,
        &mut meter,
        &mut |line| lines.push(line.to_owned()),
    );
    workspace.remove(handle);
    let secrets = [request.token.expose().to_owned()];
    let reading = grader.read(&lines, &ids);
    let refused = matches!(streamed.result, Ok(3));
    let verdicts = match (failure_of(&streamed), reading.tool_uses, reading.verdicts) {
        (Some(reason), _, _) => Err(reason),
        (None, uses, _) if uses > 0 => Err("tool use".to_owned()),
        (None, _, other) => other,
    };
    let verdicts = verdicts
        .map(|list| {
            list.into_iter()
                .map(|(v, reason)| (v, clean_reason(&secrets, &reason)))
                .collect()
        })
        .map_err(|reason| clean_reason(&secrets, &printable(&reason)));
    Ok(Done {
        verdicts,
        tool_uses: reading.tool_uses,
        tokens: meter.total(),
        usage: meter.usage(),
        interrupted: streamed.interrupted,
        refused,
    })
}
