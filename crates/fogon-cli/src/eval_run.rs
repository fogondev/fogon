//! `fogon eval run`: real provider turns in the eval container, baseline against candidate
//! (FOGO-59 Part E3b-3, `.fogon/specs/FOGO-84.md`). It is the wiring of the pieces the earlier parts
//! built: the refusals in order, the signal thread, the `/dev/tty` confirmation, and the summary.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fogon_claude_code::{ClaudeCodeProvider, ClaudeInstallRenderer};
use fogon_core::evals::application::{
    ContainerEngine, EngineStatus, MAX_JOBS, RealPorts, RealReport, RealRequest, RunOptions,
    RunSide, StopTiming, SuiteSource, Terminal, compare_records, eval_credential_key, run_real,
};
use fogon_core::evals::domain::{
    Case, EVAL_IMAGE, MIN_EVAL_CLI_VERSION, RunRecord, cli_version_is_enough, printable,
    refuse_agent_context,
};
use fogon_core::factory::application::{CredentialStore, role_policy};
use fogon_core::factory::domain::{Role, StackCommands};
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{
    ContainerImage, ContainerWorkspace, FsRecordSink, FsSuite, FsWorkspace, read_records,
};
use fogon_yaml::YamlCaseParser;

use crate::eval_setup::{ProcessHost, engine, id, tag_of};
use crate::say;

/// What `fogon eval run` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct RunArgs {
    /// The role pack before the change.
    #[arg(long, value_name = "DIR")]
    baseline: PathBuf,
    /// The role pack with the change.
    #[arg(long, value_name = "DIR")]
    candidate: PathBuf,
    /// The workflow template of the baseline.
    #[arg(
        long,
        value_name = "FILE",
        default_value = "templates/workflow/brigade.json"
    )]
    baseline_workflow: PathBuf,
    /// The workflow template of the candidate.
    #[arg(
        long,
        value_name = "FILE",
        default_value = "templates/workflow/brigade.json"
    )]
    candidate_workflow: PathBuf,
    /// A case to run (repeatable); every case whose inputs changed when absent.
    #[arg(long = "case", value_name = "ID")]
    cases: Vec<String>,
    /// Runs per case and side.
    #[arg(long, value_name = "K", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    repeat: u32,
    /// Runs in flight at once (1 to 8). Runs start in plan order and are reported in plan order;
    /// the 50,000,000-token cap holds for all of them together: a run starts only when what was
    /// spent plus the budgets of the runs in flight plus its own fit under it, and every container
    /// is killed when their live total reaches it. The tokens are the same as one by one, and a run
    /// takes a little longer under load.
    #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_JOBS)))]
    jobs: u32,
    /// A directory of baseline records to reuse when their inputs match.
    #[arg(long, value_name = "DIR")]
    reuse: Option<PathBuf>,
    /// The evals directory.
    #[arg(long, value_name = "DIR", default_value = "evals")]
    evals: PathBuf,
    /// A `factory.yaml` whose prices the confirmation's estimate uses.
    #[arg(long, value_name = "FILE")]
    factory: Option<PathBuf>,
    /// Where the records are written (default `evals/runs/<run id>`).
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
    /// Keep the run roots, and print their paths. They can hold what the agent wrote, the token
    /// included when the agent managed to write it.
    #[arg(long)]
    keep: bool,
}

/// The run id: the random part of a UUID v7 as 16 lowercase hex digits. Never derived from an
/// argument, a case id or a path (E-step 1b).
pub(crate) fn run_id() -> String {
    let simple = uuid::Uuid::now_v7().simple().to_string();
    simple[simple.len() - 16..].to_owned()
}

/// The confirmation terminal: stdin is a terminal and `/dev/tty` opens; the question and the
/// answer go through `/dev/tty`, never stdin. Only `y` or `yes` confirms.
pub(crate) struct ConfirmTty {
    pub(crate) confirmed: Arc<AtomicBool>,
}

impl Terminal for ConfirmTty {
    fn available(&self) -> bool {
        std::io::stdin().is_terminal()
            && OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/tty")
                .is_ok()
    }

    fn hidden(&mut self, _: &str) -> std::io::Result<String> {
        Err(std::io::Error::other("no hidden prompt in eval run"))
    }

    fn confirm(&mut self, question: &str) -> std::io::Result<bool> {
        let mut tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
        write!(tty, "{question} ")?;
        tty.flush()?;
        let mut answer = String::new();
        BufReader::new(tty).read_line(&mut answer)?;
        let yes = matches!(answer.trim().to_lowercase().as_str(), "y" | "yes");
        // From here on a container may start: a signal stops it through the escalation.
        self.confirmed.store(yes, Ordering::SeqCst);
        Ok(yes)
    }
}

/// Watches SIGINT, SIGTERM and SIGHUP for the whole invocation. Once one arrives the flag is set,
/// and `run_real` stops the running container through the kill escalation. Before any container
/// could have started (the plan, the question) the process ends with exit code 2 instead: the
/// read of `/dev/tty` restarts after a signal and would not end.
pub(crate) fn watch_signals(
    interrupt: &Arc<AtomicBool>,
    confirmed: &Arc<AtomicBool>,
    base: PathBuf,
) -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};

    let (ready, installed) = std::sync::mpsc::channel();
    let (interrupt, confirmed) = (Arc::clone(interrupt), Arc::clone(confirmed));
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        runtime.block_on(async {
            let mut tasks = Vec::new();
            for kind in [
                SignalKind::interrupt(),
                SignalKind::terminate(),
                SignalKind::hangup(),
            ] {
                let mut stream = match signal(kind) {
                    Ok(stream) => stream,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let (interrupt, confirmed, base) =
                    (Arc::clone(&interrupt), Arc::clone(&confirmed), base.clone());
                tasks.push(tokio::spawn(async move {
                    // A later signal does nothing more: the escalation is already bounded.
                    while stream.recv().await.is_some() {
                        interrupt.store(true, Ordering::SeqCst);
                        if !confirmed.load(Ordering::SeqCst) {
                            let _ = std::fs::remove_dir_all(&base);
                            std::process::exit(2);
                        }
                    }
                }));
            }
            let _ = ready.send(Ok(()));
            for task in tasks {
                let _ = task.await;
            }
        });
    });
    installed
        .recv()
        .unwrap_or_else(|_| Err(std::io::Error::other("the signal thread ended")))
}

/// The role policies of a role pack directory, for the host-side render of what the container
/// installs. A role without a `ROLE.md` has none and cannot be a case's role.
fn policies_of(roles: &Path) -> Result<Vec<fogon_core::factory::application::RolePolicy>, String> {
    // The stack of the fixtures the cases run `cargo` on.
    let stack = StackCommands::new(vec!["cargo".to_owned()]);
    let mut policies = Vec::new();
    for role in Role::ALL {
        let Ok(text) = std::fs::read_to_string(roles.join(role.id()).join("ROLE.md")) else {
            continue;
        };
        let doc = fogon_yaml::role_doc(role, &text).map_err(|e| e.to_string())?;
        policies.push(role_policy(role, &doc.permissions, &stack));
    }
    Ok(policies)
}

/// The model of each role of a role pack directory: `defaults.model` of its `ROLE.md`. A role
/// without one has none, and runs on the provider's default.
fn models_of(roles: &Path) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut models = std::collections::BTreeMap::new();
    for role in Role::ALL {
        let Ok(text) = std::fs::read_to_string(roles.join(role.id()).join("ROLE.md")) else {
            continue;
        };
        if let Some(model) = fogon_yaml::role_model(role, &text).map_err(|e| e.to_string())? {
            models.insert(role.id().to_owned(), model);
        }
    }
    Ok(models)
}

/// Where the image's guard is, as the container sees it.
const CONTAINER_GUARD: &str = "/opt/fogon/bin/fogon";

/// Creates `path` and the directories above it that are missing, each with mode 700.
pub(crate) fn private_dirs(path: &Path) -> std::io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// `fogon eval run`: exit code 0, 1 when a pair regressed or a run did not complete, 2 when
/// refused or interrupted.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &RunArgs,
) -> ExitCode {
    match run_inner(out, store, args) {
        Ok(code) => code,
        Err(message) => {
            say(err, &format!("error: {}", printable(&message)));
            ExitCode::from(2)
        }
    }
}

/// What the invocation resolved before it can plan: everything the refusals check.
pub(crate) struct Prepared {
    pub(crate) image: ContainerImage,
    pub(crate) token: fogon_core::shared::domain::Secret,
}

/// Steps 1 to 6 of the refusals, in order (R2).
pub(crate) fn prepare(
    out: &mut dyn Write,
    store: &dyn CredentialStore,
    docker: &dyn ContainerEngine,
) -> Result<Prepared, String> {
    // 1. Before anything else: nothing is read, asked or called in an agent session.
    if let Some(reason) = refuse_agent_context(&ProcessHost) {
        return Err(reason);
    }
    // 2. The engine.
    match docker.status() {
        EngineStatus::Running { .. } => {}
        EngineStatus::NotFound => {
            return Err(
                "no container engine: install Docker or Colima, then run: fogon eval setup"
                    .to_owned(),
            );
        }
        EngineStatus::NotRunning => {
            return Err(
                "the container engine is not running: start it, then run: fogon eval run"
                    .to_owned(),
            );
        }
    }
    // 3. The image of the current tree.
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let tag = tag_of(&root)
        .map_err(|e| format!("cannot read the build context: {e}"))?
        .ok_or("run it from the root of the Fogón repository")?;
    let reference = format!("{EVAL_IMAGE}:{tag}");
    let missing = || format!("image {reference} missing or out of date: run: fogon eval setup");
    if !docker.image_present(&reference).map_err(|_| missing())? {
        return Err(missing());
    }
    // 4. Containers left by an earlier invocation: listed, never killed.
    for name in docker.running("fogon-eval-").unwrap_or_default() {
        let name = printable(&name);
        say(
            out,
            &format!("leftover container {name}: stop it with docker kill {name}"),
        );
    }
    // 5. The token, from the keychain only (E8): the caller's environment is never read.
    let token = store
        .get(&eval_credential_key())
        .ok()
        .flatten()
        .ok_or("no eval token: run: fogon eval setup")?;
    // 6. The version of Claude Code in the image.
    let info = docker.image_info(&reference).map_err(|_| missing())?;
    let version = info.claude_code_version.unwrap_or_default();
    if !cli_version_is_enough(&version) {
        let shown = if version.is_empty() {
            "unknown"
        } else {
            &version
        };
        return Err(format!(
            "the image's Claude Code {shown} is older than {MIN_EVAL_CLI_VERSION}: run: fogon eval setup --rebuild"
        ));
    }
    let image = ContainerImage::new(&info.id, "claude", &version)?;
    Ok(Prepared { image, token })
}

/// `--keep` leaves what the agent wrote on disk, and the agent could have written the token there.
fn warn_keep(out: &mut dyn Write) {
    say(
        out,
        "warning: --keep leaves the run roots on disk; the agent can write the token into them",
    );
}

/// What the arguments name, read before anything is materialized.
struct Inputs {
    rules: CostRules,
    cases: Vec<Case>,
    rubric_version: u32,
    out_dir: PathBuf,
    reuse: Vec<RunRecord>,
}

fn read_inputs(
    args: &RunArgs,
    suite: &FsSuite<YamlCaseParser>,
    run_id: &str,
) -> Result<Inputs, String> {
    let rules = match &args.factory {
        None => CostRules::default(),
        Some(path) => {
            let mut sink = Vec::new();
            let factory = crate::config::load(&mut sink, path, &crate::ProcessEnvironment)
                .ok_or_else(|| String::from_utf8_lossy(&sink).trim().to_owned())?;
            CostRules::from_factory(&factory)
        }
    };
    let mut cases: Vec<Case> = Vec::new();
    for file in suite.cases().map_err(|e| e.to_string())? {
        cases.push(
            file.case
                .map_err(|e| format!("{}: {e}", printable(&file.name)))?,
        );
    }
    let rubric_version = suite.rubric()?.version;
    let out_dir = args
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("evals/runs").join(run_id));
    if std::fs::read_dir(&out_dir).is_ok_and(|mut d| {
        d.any(|e| e.is_ok_and(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json")))
    }) {
        return Err(format!(
            "{} already holds records: choose another --out",
            printable(&out_dir.to_string_lossy())
        ));
    }
    let reuse = match &args.reuse {
        None => Vec::new(),
        Some(dir) => read_records(dir)?,
    };
    Ok(Inputs {
        rules,
        cases,
        rubric_version,
        out_dir,
        reuse,
    })
}

fn run_inner(
    out: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &RunArgs,
) -> Result<ExitCode, String> {
    let docker = engine();
    let Prepared { image, token } = prepare(out, store, &docker)?;
    let run_id = run_id();
    let suite = FsSuite::new(&args.evals, YamlCaseParser);
    let Inputs {
        rules,
        cases,
        rubric_version,
        out_dir,
        reuse,
    } = read_inputs(args, &suite, &run_id)?;
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    // Colima shares the home directory with its VM, the system temporary directory it does not.
    let base = PathBuf::from(home).join(".fogon/eval-runs").join(&run_id);
    let user = (
        id("-u").and_then(|v| v.parse().ok()).unwrap_or(0),
        id("-g").and_then(|v| v.parse().ok()).unwrap_or(0),
    );
    let emulator = crate::eval::emulator()?;
    let side = |roles: &Path,
                workflow: &Path|
     -> Result<ContainerWorkspace<ClaudeInstallRenderer>, String> {
        let inner = FsWorkspace::new(&args.evals, roles, workflow, &emulator)?.runs_under(&base);
        let renderer = ClaudeInstallRenderer::new(policies_of(roles)?, CONTAINER_GUARD, true);
        Ok(
            ContainerWorkspace::new(inner, renderer, image.clone(), user)
                .with_role_models(models_of(roles)?),
        )
    };
    let baseline = side(&args.baseline, &args.baseline_workflow)?;
    let candidate = side(&args.candidate, &args.candidate_workflow)?;

    private_dirs(&base).map_err(|e| format!("cannot create {}: {}", base.display(), e.kind()))?;
    let interrupt = Arc::new(AtomicBool::new(false));
    let confirmed = Arc::new(AtomicBool::new(false));
    if let Err(e) = watch_signals(&interrupt, &confirmed, base.clone()) {
        let _ = std::fs::remove_dir_all(&base);
        return Err(format!("cannot watch signals: {}", e.kind()));
    }
    if args.keep {
        warn_keep(out);
    }
    let mut terminal = ConfirmTty {
        confirmed: Arc::clone(&confirmed),
    };
    let sink = FsRecordSink::new(&out_dir);
    let request = RealRequest {
        cases: &cases,
        only: &args.cases,
        repeat: args.repeat,
        reuse: &reuse,
        options: RunOptions {
            rubric_version,
            keep: args.keep,
            ..RunOptions::default()
        },
        token: &token,
        run_id: &run_id,
        price_micro_usd_per_mtok: rules.highest_micro_usd_per_mtok(),
        timing: StopTiming::default(),
        jobs: args.jobs,
        interrupt: &interrupt,
    };
    let result = run_real(
        RealPorts {
            baseline: &baseline,
            candidate: &candidate,
            engine: &docker,
            provider: &ClaudeCodeProvider,
            sink: &sink,
            terminal: &mut terminal,
        },
        &request,
        out,
    );
    // The run roots go with the invocation, unless they were kept.
    if !args.keep {
        let _ = std::fs::remove_dir_all(&base);
    }
    let report = result.map_err(|e| e.0)?;
    summarize(out, &suite, &rules, &report, &out_dir)
}

/// What replaces the comparison when no run reached the model.
fn no_comparison_line(runs: usize) -> String {
    let noun = if runs == 1 { "run" } else { "runs" };
    format!("{runs} {noun} failed before the model answered; no comparison")
}

/// Step 4: the comparison of this invocation's records, what was not run, the totals; the exit code.
fn summarize(
    out: &mut dyn Write,
    suite: &FsSuite<YamlCaseParser>,
    rules: &CostRules,
    report: &RealReport,
    out_dir: &Path,
) -> Result<ExitCode, String> {
    if report.nothing_to_evaluate {
        return Ok(ExitCode::SUCCESS);
    }
    let mut baseline: Vec<RunRecord> = report.reused.clone();
    let mut candidate: Vec<RunRecord> = Vec::new();
    for run in &report.runs {
        match run.side {
            RunSide::Baseline => baseline.push(run.record.clone()),
            RunSide::Candidate => candidate.push(run.record.clone()),
        }
    }
    let mut regressed = false;
    let early = report
        .runs
        .iter()
        .filter(|run| run.failed_before_model())
        .count();
    if early > 0 && early == report.runs.len() {
        // `pass 0/1 -> 0/1` would read as a result; no turn reached the model (exit code 1 below).
        say(out, &no_comparison_line(early));
    } else if !report.runs.is_empty() {
        if early > 0 {
            say(
                out,
                &format!(
                    "warning: {early} of {} runs failed before the model answered; the comparison counts them as failures",
                    report.runs.len()
                ),
            );
        }
        let comparison = compare_records(suite, baseline, candidate, rules)?;
        regressed = comparison.regressions > 0;
        crate::eval::print_comparison(out, &comparison);
    }
    for line in &report.not_run {
        say(out, &printable(line));
    }
    say(
        out,
        &format!(
            "eval run: {} runs, {} tokens, records in {}",
            report.runs.len(),
            report.tokens,
            printable(&out_dir.to_string_lossy())
        ),
    );
    let incomplete = report.runs.iter().any(|run| {
        let turn = run.record.turns.first();
        !turn.is_some_and(|t| t.outcome == "exited" && t.exit_code == Some(0))
    });
    Ok(if report.interrupted {
        ExitCode::from(2)
    } else {
        ExitCode::from(u8::from(regressed || incomplete))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_without_a_comparison_names_the_failed_runs() {
        assert_eq!(
            no_comparison_line(2),
            "2 runs failed before the model answered; no comparison"
        );
        assert_eq!(
            no_comparison_line(1),
            "1 run failed before the model answered; no comparison"
        );
    }

    #[test]
    fn a_run_id_is_sixteen_hex_digits_and_never_repeats() {
        // AC 79
        let ids: std::collections::BTreeSet<String> = (0..1000).map(|_| run_id()).collect();
        assert_eq!(ids.len(), 1000);
        for id in ids {
            assert_eq!(id.len(), 16);
            assert!(
                id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                "{id}"
            );
        }
    }
}
