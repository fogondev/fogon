//! `run_real`: real provider turns in the eval container (FOGO-59 E1–E5, E7 outcomes, E12 kill).
//!
//! It decides what runs (selection, reuse, plan), asks before spending, and stops spending at the
//! cap: the stream is counted line by line and the container is killed when the invocation's total
//! reaches [`EVAL_TOKEN_CAP`], when the turn's own clock runs out, or when the run root grows past
//! its limit. Every kill goes through [`ContainerEngine::kill`].

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use super::{
    AgentRunner, CaseWorkspace, ClientSignal, ContainerEngine, EngineError, RecordSink, RunOptions,
    Terminal, run_case,
};
use crate::evals::domain::{
    Case, ContainerSpec, DEFAULT_CASE_BUDGET, EVAL_TOKEN_CAP, Inputs, MAX_LINE_BYTES,
    MAX_RUN_ROOT_BYTES, RunRecord, StreamEvent, Turn, TurnMeter, printable,
};
use crate::shared::domain::Secret;

/// Free space the host must have before a run is materialized (CISO N14).
pub const MIN_FREE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// The most runs `fogon eval run --jobs` starts at once.
pub const MAX_JOBS: u32 = 8;
const REDACTED: &str = "[redacted]";

/// The clock of stopping a container and of watching a silent one. The defaults are the spec's
/// (E4); tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopTiming {
    /// How often `docker kill` is sent again while the container still runs (CISO S1).
    pub retry: Duration,
    /// How long after the first kill the `docker` client gets SIGTERM.
    pub grace: Duration,
    /// How long after SIGTERM the client gets SIGKILL.
    pub kill_after: Duration,
    /// How often the run root's size is polled (CISO S5).
    pub poll: Duration,
}

impl Default for StopTiming {
    fn default() -> Self {
        Self {
            retry: Duration::from_secs(5),
            grace: Duration::from_secs(15),
            kill_after: Duration::from_secs(5),
            poll: Duration::from_secs(5),
        }
    }
}

/// A provider's CLI, seen from the core: its arguments and its stream.
pub trait AgentProvider {
    /// The provider as the metrics name it (`claude`).
    fn name(&self) -> &str;
    /// The arguments of one turn, after the image's entrypoint.
    fn turn_args(&self, message: &str, model: Option<&str>, max_turns: u32) -> Vec<String>;
    /// The arguments of the login probe the container runs before the turn.
    fn login_probe_args(&self) -> Vec<String>;
    /// One line of the stream; `None` when it is not a line of the provider's format.
    fn parse_line(&self, line: &str) -> Option<StreamEvent>;
    /// What a line of the stream says about how the turn ended (its error and text), when the line
    /// is the provider's final result. Shown to the user and stored, after redaction.
    fn result_text(&self, line: &str) -> Option<String>;
}

/// What the agent is given, on one side of the change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInputs {
    /// The role's `ROLE.md`, body and permissions.
    pub role: String,
    /// The per-turn message rendered from the workflow template.
    pub message: String,
    /// The model of the role on this side (`defaults.model` of its `ROLE.md`); the run passes it
    /// to the provider. `None` leaves the provider's own default.
    pub model: Option<String>,
}

/// A [`CaseWorkspace`] for real runs, one per side of the change.
pub trait RealWorkspace: CaseWorkspace {
    /// What the agent would receive for the case on this side.
    ///
    /// # Errors
    /// A one-line reason when it cannot be rendered.
    fn agent_inputs(&self, case: &Case) -> Result<AgentInputs, String>;

    /// The inputs a record of this case would have on this side, for reuse (E3). They include
    /// `Inputs::image`: the engine's content id of the image (`docker image inspect --format
    /// '{{.Id}}'`), not its tag, which a rebuild from the same context keeps (CISO S4, D2). The
    /// container must run by that id, so that what was recorded is what ran.
    ///
    /// # Errors
    /// A one-line reason when they cannot be told.
    fn expected_inputs(&self, case: &Case) -> Result<Inputs, String>;

    /// The `docker run` of the turn, with the provider's `args` after the entrypoint.
    ///
    /// # Errors
    /// A one-line reason when the spec is refused (a host user of 0).
    fn container_spec(
        &self,
        handle: &Self::Handle,
        name: &str,
        args: &[String],
        case: &Case,
    ) -> Result<ContainerSpec, String>;

    /// Bytes the run root holds now. Called on every stream line and by the watchdog thread every
    /// few seconds: cache it, and make it safe to call from two threads.
    fn run_root_bytes(&self, handle: &Self::Handle) -> u64;

    /// Free bytes where run roots are made.
    fn free_bytes(&self) -> u64;
}

/// Which brigade a run belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunSide {
    /// The brigade before the change.
    Baseline,
    /// The brigade with the change.
    Candidate,
}

impl RunSide {
    fn label(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Candidate => "candidate",
        }
    }
}

/// What `run_real` is asked.
#[derive(Debug)]
pub struct RealRequest<'a> {
    /// Every case of the suite.
    pub cases: &'a [Case],
    /// The cases to narrow to (`--case`); empty for all.
    pub only: &'a [String],
    /// Runs per case and side.
    pub repeat: u32,
    /// Baseline records that may be reused (`--reuse`).
    pub reuse: &'a [RunRecord],
    /// Rubric version and keep; the label and secrets are set per run.
    pub options: RunOptions,
    /// The token the container's client gets; never printed or recorded.
    pub token: &'a Secret,
    /// Names the containers: `fogon-eval-<run id>-<n>`.
    pub run_id: &'a str,
    /// API price per million tokens, in micro-USD, for the confirmation's estimate.
    pub price_micro_usd_per_mtok: u64,
    /// The kill escalation and watchdog clock.
    pub timing: StopTiming,
    /// How many runs may be in flight at once, `1..=`[`MAX_JOBS`] (anything else is clamped).
    pub jobs: u32,
    /// A stop request the caller owns (SIGINT, SIGTERM, SIGHUP): once set, the running turn is
    /// stopped through the kill escalation and no further run starts.
    pub interrupt: &'a AtomicBool,
}

/// What `run_real` talks to.
pub struct RealPorts<'a, W, E, P> {
    /// The baseline brigade's workspaces.
    pub baseline: &'a W,
    /// The candidate brigade's workspaces.
    pub candidate: &'a W,
    /// The engine.
    pub engine: &'a E,
    /// The provider.
    pub provider: &'a P,
    /// Where records go.
    pub sink: &'a (dyn RecordSink + Sync),
    /// The person at the terminal.
    pub terminal: &'a mut dyn Terminal,
}

/// Why the invocation did not run (exit code 2). The text is one line for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct RealError(pub String);

fn refuse<T>(message: impl Into<String>) -> Result<T, RealError> {
    Err(RealError(message.into()))
}

/// One run that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealRunReport {
    /// Which side it was.
    pub side: RunSide,
    /// Which repeat (from 0).
    pub repeat: u32,
    /// The stored record.
    pub record: RunRecord,
    /// The line a refused container printed, redacted.
    pub finding: Option<String>,
    /// Stream lines the provider could not parse.
    pub unparsed: u32,
}

impl RealRunReport {
    /// The turn ended badly and used no tokens: the model never answered, so the run says nothing
    /// about the roles it was meant to compare.
    #[must_use]
    pub fn failed_before_model(&self) -> bool {
        self.record.turns.first().is_none_or(|t| {
            t.usage.is_empty() && !(t.outcome == "exited" && t.exit_code == Some(0))
        })
    }
}

/// What an invocation did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RealReport {
    /// No case's inputs changed: nothing was planned.
    pub nothing_to_evaluate: bool,
    /// Cases named by `--case` whose inputs are the same on both sides.
    pub skipped_unchanged: Vec<String>,
    /// Baseline records reused instead of run.
    pub reused: Vec<RunRecord>,
    /// The runs, in order.
    pub runs: Vec<RealRunReport>,
    /// Runs that did not start, with why: `<case> <side>: not run (budget)`.
    pub not_run: Vec<String>,
    /// Tokens spent by the whole invocation.
    pub tokens: u64,
    /// The invocation was stopped by `RealRequest::interrupt`.
    pub interrupted: bool,
}

struct Planned<'a> {
    case: &'a Case,
    side: RunSide,
    repeat: u32,
}

/// Selects, plans, asks and runs. Progress goes to `out`.
///
/// # Errors
/// [`RealError`] when the invocation is refused before spending (unknown case, plan over the cap,
/// no terminal, a "no" answer, too little disk) or a workspace or record cannot be made.
pub fn run_real<W, E, P>(
    ports: RealPorts<'_, W, E, P>,
    request: &RealRequest<'_>,
    out: &mut dyn Write,
) -> Result<RealReport, RealError>
where
    W: RealWorkspace + Sync,
    W::Handle: Sync,
    E: ContainerEngine + Sync,
    P: AgentProvider + Sync,
{
    let RealPorts {
        baseline,
        candidate,
        engine,
        provider,
        sink,
        terminal,
    } = ports;
    let mut report = RealReport::default();
    let selected = select(baseline, candidate, request, &mut report, out)?;
    if selected.is_empty() {
        report.nothing_to_evaluate = true;
        let _ = writeln!(out, "nothing to evaluate: no case's inputs changed");
        return Ok(report);
    }
    let planned = plan(baseline, provider, request, &selected, &mut report)?;
    // Saturating: a huge `budget.tokens` must fail the check, not wrap past it (CISO S3).
    let estimate = planned.iter().fold(0u64, |sum, p| {
        sum.saturating_add(p.case.budget.tokens.unwrap_or(DEFAULT_CASE_BUDGET))
    });
    if estimate > EVAL_TOKEN_CAP {
        return refuse(format!(
            "plan needs about {estimate} tokens, over the {EVAL_TOKEN_CAP} cap: narrow it with --case or --reuse"
        ));
    }
    let _ = writeln!(
        out,
        "plan: {} runs, {} reused, about {estimate} tokens",
        planned.len(),
        report.reused.len()
    );
    if !terminal.available() {
        return refuse("eval run needs an interactive terminal to confirm spending");
    }
    let micro = u128::from(estimate) * u128::from(request.price_micro_usd_per_mtok) / 1_000_000;
    let question = format!(
        "Spend up to {estimate} tokens (~${}.{:02} at API prices; cap {EVAL_TOKEN_CAP}) on {} runs? [y/N]",
        micro / 1_000_000,
        micro % 1_000_000 / 10_000,
        planned.len()
    );
    match terminal.confirm(&question) {
        Ok(true) => {}
        Ok(false) => return refuse("not confirmed: nothing was run"),
        Err(error) => return refuse(format!("cannot read the answer: {}", error.kind())),
    }
    for record in &report.reused {
        sink.store(record).map_err(RealError)?;
    }
    execute(
        &Exec {
            baseline,
            candidate,
            engine,
            provider,
            sink,
            request,
        },
        &planned,
        &mut report,
        out,
    )?;
    Ok(report)
}

fn select<'a, W: RealWorkspace>(
    baseline: &W,
    candidate: &W,
    request: &RealRequest<'a>,
    report: &mut RealReport,
    out: &mut dyn Write,
) -> Result<Vec<&'a Case>, RealError> {
    if let Some(unknown) = request
        .only
        .iter()
        .find(|id| !request.cases.iter().any(|c| &c.id == *id))
    {
        return refuse(format!("no such case: {}", printable(unknown)));
    }
    let mut selected = Vec::new();
    for case in request.cases {
        if !request.only.is_empty() && !request.only.contains(&case.id) {
            continue;
        }
        let side = |ws: &W| {
            ws.agent_inputs(case)
                .map_err(|e| RealError(format!("{}: {e}", printable(&case.id))))
        };
        if side(baseline)? == side(candidate)? {
            // Only a case the user named is worth a line; the rest were never asked for.
            if !request.only.is_empty() {
                let _ = writeln!(out, "skipped (unchanged): {}", printable(&case.id));
                report.skipped_unchanged.push(case.id.clone());
            }
        } else {
            selected.push(case);
        }
    }
    Ok(selected)
}

fn plan<'a, W: RealWorkspace, P: AgentProvider>(
    baseline: &W,
    provider: &P,
    request: &RealRequest<'_>,
    selected: &[&'a Case],
    report: &mut RealReport,
) -> Result<Vec<Planned<'a>>, RealError> {
    let repeat = request.repeat.max(1);
    let mut planned = Vec::new();
    for case in selected {
        let mut expected = baseline
            .expected_inputs(case)
            .map_err(|e| RealError(format!("{}: {e}", printable(&case.id))))?;
        expected.rubric_version = request.options.rubric_version;
        provider.name().clone_into(&mut expected.runner);
        let found: Vec<&RunRecord> = request
            .reuse
            .iter()
            // A record without an image id is never reused, whatever the workspace says (E3).
            .filter(|r| r.case == case.id && r.inputs.image.is_some() && r.inputs == expected)
            .take(repeat as usize)
            .collect();
        let reused = u32::try_from(found.len()).unwrap_or(repeat);
        report.reused.extend(found.into_iter().cloned());
        for n in 0..repeat {
            if n >= reused {
                planned.push(Planned {
                    case,
                    side: RunSide::Baseline,
                    repeat: n,
                });
            }
            planned.push(Planned {
                case,
                side: RunSide::Candidate,
                repeat: n,
            });
        }
    }
    Ok(planned)
}

/// What the loop shares.
struct Exec<'a, W, E, P> {
    baseline: &'a W,
    candidate: &'a W,
    engine: &'a E,
    provider: &'a P,
    sink: &'a (dyn RecordSink + Sync),
    request: &'a RealRequest<'a>,
}

/// What a worker hands back: the finished run, or why the invocation must end.
type Finish = Result<Ran, RealError>;

struct Ran {
    record: RunRecord,
    kept: Option<String>,
    notes: Notes,
}

/// What the plan did with a run, held until every run before it has been printed.
enum Slot {
    Ran(Box<Ran>),
    Skipped(String),
}

/// Sends the run's end when the worker leaves, also by a panic, so the scheduler never waits for a
/// run that is gone.
struct Ending<'a> {
    done: &'a Sender<(usize, Finish)>,
    index: usize,
    sent: bool,
}

impl Ending<'_> {
    fn send(mut self, finish: Finish) {
        self.sent = true;
        let _ = self.done.send((self.index, finish));
    }
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        if !self.sent {
            let _ = self.done.send((
                self.index,
                Err(RealError("a run ended abnormally".to_owned())),
            ));
        }
    }
}

/// Where the invocation stands: what finished runs spent, what runs in flight may still spend,
/// why nothing more starts, and the runs not yet printed.
#[derive(Default)]
struct Schedule {
    spent: u64,
    reserved: u64,
    in_flight: usize,
    stopped: Option<&'static str>,
    failure: Option<RealError>,
    slots: BTreeMap<usize, Slot>,
    printed: usize,
    total: u64,
}

impl Schedule {
    fn stop(&mut self, reason: &'static str) {
        // An interrupt is the reason that stands, as it always was.
        if self.stopped != Some("interrupted") {
            self.stopped = Some(reason);
        }
    }

    /// A run ended: its reservation becomes what it spent.
    fn finish(&mut self, budget: u64, index: usize, finish: Finish, report: &mut RealReport) {
        self.in_flight -= 1;
        self.reserved = self.reserved.saturating_sub(budget);
        match finish {
            Err(error) => {
                self.failure.get_or_insert(error);
            }
            Ok(ran) => {
                self.spent = self.spent.saturating_add(ran.notes.tokens);
                match ran.record.turns.first().map(|t| t.outcome.as_str()) {
                    Some("budget") => self.stop("budget"),
                    Some("refused") => self.stop("stopped after a refused run"),
                    _ => {}
                }
                if ran.notes.interrupted {
                    report.interrupted = true;
                    self.stopped = Some("interrupted");
                }
                self.slots.insert(index, Slot::Ran(Box::new(ran)));
            }
        }
    }

    /// Prints, in plan order, every run whose predecessors are all printed.
    fn flush(&mut self, planned: &[Planned<'_>], report: &mut RealReport, out: &mut dyn Write) {
        while let Some(slot) = self.slots.remove(&self.printed) {
            let run = &planned[self.printed];
            self.printed += 1;
            let name = format!("{} {}", printable(&run.case.id), run.side.label());
            match slot {
                Slot::Skipped(line) => {
                    let _ = writeln!(out, "{line}");
                    report.not_run.push(line);
                }
                Slot::Ran(ran) => {
                    let Ran {
                        record,
                        kept,
                        notes,
                    } = *ran;
                    self.total = self.total.saturating_add(notes.tokens);
                    let turn = record.turns.first().map(|t| t.outcome.as_str());
                    let _ = writeln!(
                        out,
                        "{name} #{}: {}, {} tokens (total {}){}",
                        run.repeat + 1,
                        printable(turn.unwrap_or("unknown")),
                        notes.tokens,
                        self.total,
                        if notes.interrupted {
                            " (interrupted)"
                        } else {
                            ""
                        }
                    );
                    if let Some(finding) = &notes.finding {
                        let _ = writeln!(out, "  {finding}");
                    }
                    if let Some(kept) = &kept {
                        let _ = writeln!(out, "  kept: {}", printable(kept));
                    }
                    report.runs.push(finished(run, record, notes));
                }
            }
        }
    }
}

/// Starts the planned runs in order, at most `request.jobs` at once, and reports them in order.
///
/// The cap is kept twice. A run starts only when what finished runs spent, plus the budgets of the
/// runs in flight, plus its own budget stay within [`EVAL_TOKEN_CAP`]; when they do not and
/// something is in flight it waits for that run (whose reservation becomes what it really spent),
/// and when nothing is in flight it is `not run (budget)`. And every stream adds its tokens to one
/// live total, so a container is killed when all of them together reach the cap.
fn execute<W, E, P>(
    exec: &Exec<'_, W, E, P>,
    planned: &[Planned<'_>],
    report: &mut RealReport,
    out: &mut dyn Write,
) -> Result<(), RealError>
where
    W: RealWorkspace + Sync,
    W::Handle: Sync,
    E: ContainerEngine + Sync,
    P: AgentProvider + Sync,
{
    let request = exec.request;
    let jobs = request.jobs.clamp(1, MAX_JOBS) as usize;
    let live = AtomicU64::new(0);
    let (done, finished) = channel::<(usize, Finish)>();
    let budget_of = |index: usize| {
        planned[index]
            .case
            .budget
            .tokens
            .unwrap_or(DEFAULT_CASE_BUDGET)
    };
    let mut state = Schedule::default();
    let mut next = 0usize;
    std::thread::scope(|scope| {
        while state.in_flight > 0 || (next < planned.len() && state.failure.is_none()) {
            if next < planned.len() && state.failure.is_none() {
                let run = &planned[next];
                if request.interrupt.load(Ordering::SeqCst) {
                    report.interrupted = true;
                    state.stopped = Some("interrupted");
                }
                let budget = budget_of(next);
                let fits = state
                    .spent
                    .saturating_add(state.reserved)
                    .saturating_add(budget)
                    <= EVAL_TOKEN_CAP;
                let skip = state
                    .stopped
                    .or((!fits && state.in_flight == 0).then_some("budget"));
                if let Some(reason) = skip {
                    let name = format!("{} {}", printable(&run.case.id), run.side.label());
                    let skipped = format!("{name}: not run ({reason})");
                    state.slots.insert(next, Slot::Skipped(skipped));
                    next += 1;
                } else if fits && state.in_flight < jobs {
                    let workspace = match run.side {
                        RunSide::Baseline => exec.baseline,
                        RunSide::Candidate => exec.candidate,
                    };
                    if workspace.free_bytes() < MIN_FREE_BYTES {
                        state.failure = Some(RealError("not enough free disk space to run".into()));
                    } else {
                        state.reserved = state.reserved.saturating_add(budget);
                        state.in_flight += 1;
                        let (index, live, done) = (next, &live, &done);
                        next += 1;
                        scope.spawn(move || {
                            let ending = Ending {
                                done,
                                index,
                                sent: false,
                            };
                            ending.send(run_one(exec, run, index, workspace, live));
                        });
                    }
                } else if let Ok((index, finish)) = finished.recv() {
                    state.finish(budget_of(index), index, finish, report);
                }
            } else if let Ok((index, finish)) = finished.recv() {
                state.finish(budget_of(index), index, finish, report);
            }
            state.flush(planned, report, out);
        }
    });
    state.flush(planned, report, out);
    report.tokens = state.spent;
    state.failure.map_or(Ok(()), Err)
}

/// One run, on its own thread: its runner, its notes, its record.
fn run_one<W, E, P>(
    exec: &Exec<'_, W, E, P>,
    run: &Planned<'_>,
    index: usize,
    workspace: &W,
    live: &AtomicU64,
) -> Finish
where
    W: RealWorkspace + Sync,
    W::Handle: Sync,
    E: ContainerEngine + Sync,
    P: AgentProvider + Sync,
{
    let request = exec.request;
    let runner = ContainerRunner {
        workspace,
        engine: exec.engine,
        provider: exec.provider,
        token: request.token,
        name: format!("fogon-eval-{}-{}", request.run_id, index + 1),
        timing: request.timing,
        interrupt: request.interrupt,
        live,
        notes: RefCell::default(),
    };
    let mut options = request.options.clone();
    options.label = Some(run.side.label().to_owned());
    options.secrets.push(request.token.expose().to_owned());
    let outcome = run_case(workspace, &runner, exec.sink, run.case, &options).map_err(|e| {
        RealError(format!(
            "{}: {}",
            printable(&run.case.id),
            e.replace(request.token.expose(), REDACTED)
        ))
    })?;
    Ok(Ran {
        record: outcome.record,
        kept: outcome.kept,
        notes: runner.notes.into_inner(),
    })
}

/// What the report keeps of a run that happened.
fn finished(run: &Planned<'_>, record: RunRecord, notes: Notes) -> RealRunReport {
    RealRunReport {
        side: run.side,
        repeat: run.repeat,
        record,
        finding: if notes.interrupted {
            Some("interrupted".to_owned())
        } else {
            notes.finding
        },
        unparsed: notes.unparsed,
    }
}

/// What a turn leaves besides its record.
#[derive(Debug, Default)]
struct Notes {
    interrupted: bool,
    tokens: u64,
    finding: Option<String>,
    unparsed: u32,
}

/// Kills the container when dropped while armed, so a panic or an early return cannot leave a
/// container spending uncounted (CISO N22).
struct KillOnDrop<'a, E: ContainerEngine> {
    engine: &'a E,
    name: &'a str,
    armed: bool,
}

impl<E: ContainerEngine> Drop for KillOnDrop<'_, E> {
    fn drop(&mut self) {
        if self.armed {
            self.engine.kill(self.name);
        }
    }
}

struct ContainerRunner<'a, W, E, P> {
    workspace: &'a W,
    engine: &'a E,
    provider: &'a P,
    token: &'a Secret,
    name: String,
    timing: StopTiming,
    interrupt: &'a AtomicBool,
    live: &'a AtomicU64,
    notes: RefCell<Notes>,
}

/// Why a turn was stopped from the host.
#[derive(Default)]
pub(super) struct Stops {
    pub over_cap: bool,
    /// A line over the bound, or a stream with more message ids than the meter keeps.
    pub oversize: bool,
    pub disk: bool,
}

impl<W, E, P> AgentRunner<W::Handle> for ContainerRunner<'_, W, E, P>
where
    W: RealWorkspace + Sync,
    W::Handle: Sync,
    E: ContainerEngine + Sync,
    P: AgentProvider,
{
    fn kind(&self) -> String {
        self.provider.name().to_owned()
    }

    fn run(&self, handle: &W::Handle, case: &Case) -> Turn {
        let started = Instant::now();
        let turn = |outcome: &str, exit_code: Option<i32>, meter: &TurnMeter| Turn {
            role: case.role.clone(),
            outcome: outcome.to_owned(),
            exit_code,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            num_turns: meter.num_turns(),
            usage: meter.usage(),
            tool_calls: meter.tool_calls().to_vec(),
            tool_calls_omitted: meter.tool_calls_omitted(),
            reason: None,
        };
        let mut meter = TurnMeter::new(self.provider.name());
        let spec = self
            .workspace
            .agent_inputs(case)
            .and_then(|inputs| {
                let args = self.provider.turn_args(
                    &inputs.message,
                    inputs.model.as_deref().or(case.model.as_deref()),
                    case.limits.max_turns,
                );
                self.workspace
                    .container_spec(handle, &self.name, &args, case)
            })
            .map(ContainerSpec::with_token);
        let Ok(spec) = spec else {
            return turn("crashed", None, &meter);
        };
        let limit = Duration::from_secs(case.limits.timeout_seconds);
        let Streamed {
            result,
            stops,
            timed_out,
            interrupted,
            last_line,
            last_result,
        } = self.stream(&spec, handle, limit, &mut meter);
        let (outcome, exit_code) = match result {
            _ if stops.over_cap => ("budget", None),
            _ if timed_out => ("timeout", None),
            _ if stops.oversize || stops.disk || interrupted => ("crashed", None),
            Ok(3) => ("refused", Some(3)),
            Ok(code) => ("exited", Some(code)),
            Err(_) => ("crashed", None),
        };
        let mut notes = self.notes.borrow_mut();
        notes.interrupted = interrupted;
        notes.tokens = meter.total();
        notes.unparsed = meter.unparsed();
        // A turn that ends badly says why: the provider's `result` line when it printed one, the
        // last line otherwise. A clean exit has nothing to say.
        let failed = outcome == "refused" || (outcome == "exited" && exit_code != Some(0));
        let mut ended = turn(outcome, exit_code, &meter);
        if failed {
            let reason = reason_of(self.token.expose(), last_result, &last_line);
            notes.finding = Some(reason.clone());
            ended.reason = Some(reason);
        }
        ended
    }
}

/// The longest reason kept, in characters.
const REASON_CHARS: usize = 200;

/// Why a turn failed, for the record and the terminal: redacted first and bounded after, so that
/// a token the bound would cut in two is not left half visible.
fn reason_of(token: &str, last_result: Option<String>, last_line: &str) -> String {
    let text = last_result.unwrap_or_else(|| last_line.to_owned());
    let text = if token.is_empty() {
        text
    } else {
        text.replace(token, REDACTED)
    };
    printable(&text.chars().take(REASON_CHARS).collect::<String>())
}

/// How a container's stream ended.
pub(super) struct Streamed {
    pub result: Result<i32, EngineError>,
    pub stops: Stops,
    pub timed_out: bool,
    pub interrupted: bool,
    /// The last line that was not blank, as it came.
    pub last_line: String,
    /// The text of the last `result` line, when the provider printed one.
    pub last_result: Option<String>,
}

/// The thread that stops a container from outside the stream: it kills at the turn's deadline
/// (CISO N21) and when the run root outgrows its limit, also for a container that prints nothing
/// (S5), and once told to stop it keeps trying until `run` returns (S1).
struct Watchdog<'a, E> {
    engine: &'a E,
    root_bytes: &'a (dyn Fn() -> u64 + Sync),
    name: &'a str,
    limit: Duration,
    timing: StopTiming,
    timed_out: &'a AtomicBool,
    disk: &'a AtomicBool,
    /// The caller's stop request, and whether this turn was stopped by it.
    interrupt: &'a AtomicBool,
    interrupted: &'a AtomicBool,
}

/// How often the watchdog looks at the caller's stop request.
const INTERRUPT_CHECK: Duration = Duration::from_millis(250);

impl<E: ContainerEngine> Watchdog<'_, E> {
    /// Runs until the sender is dropped, which is when `run` has returned (or unwound).
    fn watch(&self, stop: &Receiver<()>) {
        let timing = self.timing;
        let started = Instant::now();
        let mut stopped_at: Option<Instant> = None;
        let mut last_kill = started;
        // How far the escalation went: 0 only `docker kill`, 1 SIGTERM sent, 2 SIGKILL sent.
        let mut stage = 0u8;
        loop {
            let wait = match stopped_at {
                None => timing
                    .poll
                    .min(INTERRUPT_CHECK)
                    .min(self.limit.saturating_sub(started.elapsed())),
                Some(at) => {
                    let next = match stage {
                        0 => timing.grace,
                        1 => timing.grace + timing.kill_after,
                        _ => timing.retry,
                    };
                    timing.retry.min(next.saturating_sub(at.elapsed()))
                }
            };
            match stop.recv_timeout(wait) {
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(()) if stopped_at.is_none() => {
                    stopped_at = Some(Instant::now());
                    self.engine.kill(self.name);
                    last_kill = Instant::now();
                    continue;
                }
                Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            }
            let Some(at) = stopped_at else {
                if self.interrupt.load(Ordering::SeqCst) {
                    self.interrupted.store(true, Ordering::SeqCst);
                } else if started.elapsed() >= self.limit {
                    self.timed_out.store(true, Ordering::SeqCst);
                } else if (self.root_bytes)() > MAX_RUN_ROOT_BYTES {
                    self.disk.store(true, Ordering::SeqCst);
                } else {
                    continue;
                }
                stopped_at = Some(Instant::now());
                self.engine.kill(self.name);
                last_kill = Instant::now();
                continue;
            };
            let since = at.elapsed();
            if stage == 0 && since >= timing.grace {
                self.engine.stop_client(self.name, ClientSignal::Terminate);
                stage = 1;
            } else if stage == 1 && since >= timing.grace + timing.kill_after {
                self.engine.stop_client(self.name, ClientSignal::Kill);
                // The client is gone, but the container may not be: one last kill by name.
                self.engine.kill(self.name);
                last_kill = Instant::now();
                stage = 2;
            }
            if last_kill.elapsed() >= timing.retry {
                self.engine.kill(self.name);
                last_kill = Instant::now();
            }
        }
    }
}

/// What one container stream needs, shared by agent turns and grader calls (G4 of FOGO-65).
pub(super) struct StreamJob<'a, E> {
    /// The engine.
    pub engine: &'a E,
    /// The container's name, for every kill.
    pub name: &'a str,
    /// The token the client gets.
    pub token: &'a Secret,
    /// The turn's own clock.
    pub limit: Duration,
    /// The kill escalation and watchdog clock.
    pub timing: StopTiming,
    /// The caller's stop request.
    pub interrupt: &'a AtomicBool,
    /// The tokens every stream of the invocation has counted so far, this one's included as it
    /// goes: the cap is checked against it.
    pub counted: &'a AtomicU64,
    /// Bytes the run root holds now; callable from two threads.
    pub root_bytes: &'a (dyn Fn() -> u64 + Sync),
    /// One line of the stream, as the provider reads it.
    pub parse_line: &'a dyn Fn(&str) -> Option<StreamEvent>,
    /// What a line says about how the turn ended.
    pub result_text: &'a dyn Fn(&str) -> Option<String>,
}

impl<W, E, P> ContainerRunner<'_, W, E, P>
where
    W: RealWorkspace + Sync,
    W::Handle: Sync,
    E: ContainerEngine + Sync,
    P: AgentProvider,
{
    fn stream(
        &self,
        spec: &ContainerSpec,
        handle: &W::Handle,
        limit: Duration,
        meter: &mut TurnMeter,
    ) -> Streamed {
        let root_bytes = || self.workspace.run_root_bytes(handle);
        stream_container(
            &StreamJob {
                engine: self.engine,
                name: &self.name,
                token: self.token,
                limit,
                timing: self.timing,
                interrupt: self.interrupt,
                counted: self.live,
                root_bytes: &root_bytes,
                parse_line: &|line| self.provider.parse_line(line),
                result_text: &|line| self.provider.result_text(line),
            },
            spec,
            meter,
            &mut |_| {},
        )
    }
}

/// Adds what the stream counted since the last line to the invocation's live total, and returns
/// that total.
fn count(live: &AtomicU64, total: u64, counted: &mut u64) -> u64 {
    let added = total.saturating_sub(std::mem::replace(counted, total));
    live.fetch_add(added, Ordering::SeqCst)
        .saturating_add(added)
}

/// Runs the container, counting its stream line by line and killing it at the cap, at an overlong
/// line, past the disk limit, or when the limit runs out on its own clock. `tap` sees every line.
pub(super) fn stream_container<E: ContainerEngine + Sync>(
    job: &StreamJob<'_, E>,
    spec: &ContainerSpec,
    meter: &mut TurnMeter,
    tap: &mut dyn FnMut(&str),
) -> Streamed {
    {
        let name = job.name;
        let engine = job.engine;
        let limit = job.limit;
        let timed_out = AtomicBool::new(false);
        let disk = AtomicBool::new(false);
        let interrupted = AtomicBool::new(false);
        let mut stops = Stops::default();
        let mut last_line = String::new();
        let mut last_result: Option<String> = None;
        let mut killed = false;
        // What this stream has added to `job.counted` so far.
        let mut counted = 0u64;
        let mut guard = KillOnDrop {
            engine,
            name,
            armed: true,
        };
        let watchdog = Watchdog {
            engine,
            root_bytes: job.root_bytes,
            name,
            limit,
            timing: job.timing,
            timed_out: &timed_out,
            disk: &disk,
            interrupt: job.interrupt,
            interrupted: &interrupted,
        };
        let result = std::thread::scope(|scope| {
            let (stop, stopped) = channel::<()>();
            scope.spawn(move || watchdog.watch(&stopped));
            let mut on_line = |line: &str| {
                tap(line);
                if !line.trim().is_empty() {
                    line.clone_into(&mut last_line);
                    if let Some(text) = (job.result_text)(line) {
                        last_result = Some(text);
                    }
                }
                if killed {
                    return;
                }
                if line.len() > MAX_LINE_BYTES {
                    stops.oversize = true;
                } else {
                    match (job.parse_line)(line) {
                        Some(event) => meter.feed(event),
                        None => meter.unparsed_line(),
                    }
                    let live = count(job.counted, meter.total(), &mut counted);
                    if meter.too_many_ids() {
                        stops.oversize = true;
                    } else if live >= EVAL_TOKEN_CAP {
                        stops.over_cap = true;
                    } else if (job.root_bytes)() > MAX_RUN_ROOT_BYTES {
                        stops.disk = true;
                    }
                }
                if stops.over_cap || stops.oversize || stops.disk {
                    killed = true;
                    // The watchdog kills, retries and escalates: the stream is never blocked on it.
                    let _ = stop.send(());
                }
            };
            // Dropping `stop` when `run` returns, or unwinds, ends the watchdog.
            engine.run(spec, Some(job.token), &mut on_line)
        });
        // The container is gone (`--rm`, or killed above): nothing is left to kill.
        guard.armed = false;
        stops.disk |= disk.load(Ordering::SeqCst);
        Streamed {
            result,
            stops,
            timed_out: timed_out.load(Ordering::SeqCst),
            interrupted: interrupted.load(Ordering::SeqCst),
            last_line,
            last_result,
        }
    }
}
