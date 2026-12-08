use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::check::{MAX_SCENARIO_BYTES, RunRequest, check_request};
use super::exec_ports::{
    Builder, BuiltBinaries, CloneState, Emulator, EvidenceStore, InputLine, ProcessRunner, Sandbox,
    Source, SourceClone, StepSpec, Workspace,
};
use super::ports::{QaFilesystem, ScenarioParser};
use super::provision::{provision, unchanged};
use crate::qa::domain::{
    BASE_BRANCH, ExitKind, Input, Normalizer, PlaceholderValues, Refusal, Scenario,
    ScenarioSummary, Step, StepOutcome, StepRecord, StepStatus, ValidatedScenario, classify,
    evidence_text, is_canonical_url, render, slug, unified_diff,
};
use crate::shared::domain::quote;

/// The fixed `PATH` of every step after its own `bin/`.
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// Timeout of a step that sets none, in seconds.
const DEFAULT_TIMEOUT_S: u32 = 30;
/// Where the provider emulator's script goes, in the step's private `bin/`.
const PROVIDER_SCRIPT: &str = "bin/fogon-provider-emulator.json";
/// The terminal type of a step under a pseudo-terminal.
const TERM: &str = "xterm-256color";
/// The variable that points `fogon` at the emulator's Unix socket.
const MULTICA_SOCKET_ENV: &str = "FOGON_MULTICA_SOCKET";
/// The Multica emulator, a binary of the build.
const MULTICA_EMULATOR: &str = "fogon-multica-emulator";

/// Everything `fogon qa run` talks to.
#[derive(Clone, Copy)]
pub struct RunDeps<'a> {
    /// Read-only filesystem checks.
    pub fs: &'a dyn QaFilesystem,
    /// YAML scenarios.
    pub parser: &'a dyn ScenarioParser,
    /// Git facts and temporary directories.
    pub workspace: &'a dyn Workspace,
    /// The build of a checkout.
    pub builder: &'a dyn Builder,
    /// Steps and emulators.
    pub runner: &'a dyn ProcessRunner,
    /// Evidence files.
    pub store: &'a dyn EvidenceStore,
    /// The repository the code to build comes from.
    pub source: &'a dyn Source,
}

/// An evidence store that remembers what it wrote, for the bundle at the end of the run.
struct Recording<'a> {
    inner: &'a dyn EvidenceStore,
    written: RefCell<Vec<(PathBuf, String)>>,
}

impl EvidenceStore for Recording<'_> {
    fn exists(&self, dir: &Path) -> bool {
        self.inner.exists(dir)
    }

    fn write(&self, dir: &Path, file: &str, text: &str) -> Result<(), String> {
        self.inner.write(dir, file, text)?;
        self.written
            .borrow_mut()
            .push((dir.join(file), text.to_owned()));
        Ok(())
    }
}

/// The bundle is cut here.
const BUNDLE_CAP: usize = 2 * 1024 * 1024;

/// What `fogon qa run` prints and exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// Exit code: 0 all good, 1 a step failed, 2 refused, 3 build failed.
    pub code: u8,
    /// Lines for stdout.
    pub stdout: Vec<String>,
    /// The one line for stderr when the run was refused or the build failed.
    pub stderr: Option<String>,
}

impl RunOutcome {
    fn refused(refusal: &Refusal) -> Self {
        Self {
            code: 2,
            stdout: Vec::new(),
            stderr: Some(format!("qa: {refusal}")),
        }
    }
}

/// A checkout of QA's (`--repo`, `--base`): where scenarios, seeds and scripts are read from.
struct Target {
    label: &'static str,
    path: PathBuf,
    commit: String,
}

/// A [`Target`] with the runner's own clone, the only thing that is ever built.
struct Checkout {
    label: &'static str,
    /// QA's checkout: data only.
    path: PathBuf,
    commit: String,
    url: String,
    branch: String,
    clone: Box<dyn SourceClone>,
    before: CloneState,
}

impl Checkout {
    fn source(&self) -> (String, String, String) {
        (self.url.clone(), self.branch.clone(), self.commit.clone())
    }
}

/// Runs a request: first cleans up what earlier, interrupted runs left behind, then checks the
/// request, builds each checkout, runs every scenario on each and writes the evidence.
/// `caller_home` is the caller's real home, shown as `~` in the evidence.
#[must_use]
pub fn run_request(request: &RunRequest, caller_home: &str, deps: &RunDeps<'_>) -> RunOutcome {
    // Before anything else: no handler can catch `kill -9` or a crash, so recovery is at start.
    let note = match deps.workspace.sweep() {
        Ok(0) => None,
        Ok(swept) => Some(format!("swept {swept} earlier interrupted run(s)")),
        Err(reason) => Some(format!(
            "warning: earlier runs were not cleaned up: {reason}"
        )),
    };
    let mut outcome = run_checked(request, caller_home, deps);
    if let Some(note) = note {
        outcome.stdout.insert(0, note);
    }
    outcome
}

fn run_checked(request: &RunRequest, caller_home: &str, deps: &RunDeps<'_>) -> RunOutcome {
    let scenarios = match check_request(request, deps.fs, deps.parser) {
        Ok(scenarios) => scenarios,
        Err(refusal) => return RunOutcome::refused(&refusal),
    };
    let (targets, out) = match preflight(request, &scenarios, deps) {
        Ok(ready) => ready,
        Err(refusal) => return RunOutcome::refused(&refusal),
    };
    let checkouts = match provision_all(targets, request, deps) {
        Ok(checkouts) => checkouts,
        Err(refusal) => return RunOutcome::refused(&refusal),
    };
    let recording = Recording {
        inner: deps.store,
        written: RefCell::new(Vec::new()),
    };
    let deps = &RunDeps {
        store: &recording,
        ..*deps
    };
    let mut outcome = execute(&checkouts, &scenarios, &out, caller_home, deps);
    // A refusal (exit 2) writes nothing.
    if outcome.code != 2
        && let Err(reason) = write_bundle(request, &checkouts, &out, &recording, deps)
    {
        outcome.code = outcome.code.max(1);
        outcome
            .stdout
            .push(format!("ERROR evidence bundle: {reason}"));
    }
    outcome
}

/// The runner's own clone of each target, proven to hold the commit (behavior 11).
fn provision_all(
    targets: Vec<Target>,
    request: &RunRequest,
    deps: &RunDeps<'_>,
) -> Result<Vec<Checkout>, Refusal> {
    let url = deps
        .source
        .home_url(&request.project)
        .map_err(|reason| Refusal::new(format!("--project: {reason}")))?;
    if !is_canonical_url(&url) {
        return Err(Refusal::new(format!(
            "--project {}: its home repository must be https://github.com/<owner>/<name>",
            quote(&request.project)
        )));
    }
    let mut checkouts = Vec::new();
    for target in targets {
        let (flag, branch) = if target.label == "head" {
            ("--commit", request.branch.as_str())
        } else {
            ("--base-commit", BASE_BRANCH)
        };
        let made = provision(deps.source, &url, branch, flag, &target.commit)?;
        if !deps.workspace.has_test_credential_store(made.clone.path()) {
            return Err(Refusal::new(format!(
                "{flag}: the commit has no test-credential-store feature in fogon-cli"
            )));
        }
        checkouts.push(Checkout {
            label: target.label,
            path: target.path,
            commit: target.commit,
            url: url.clone(),
            branch: branch.to_owned(),
            clone: made.clone,
            before: made.before,
        });
    }
    Ok(checkouts)
}

/// Builds each clone and runs every scenario on each.
fn execute(
    checkouts: &[Checkout],
    scenarios: &[ValidatedScenario],
    out: &Path,
    caller_home: &str,
    deps: &RunDeps<'_>,
) -> RunOutcome {
    let out = out.to_path_buf();
    let builds = match build_all(checkouts, &out, caller_home, deps) {
        Ok(builds) => builds,
        Err(failed) => return failed,
    };
    for built in &builds {
        for scenario in scenarios {
            if let Err(refusal) = check_programs(scenario.scenario(), built) {
                return RunOutcome::refused(&refusal);
            }
        }
    }
    let mut result = RunOutcome {
        code: 0,
        stdout: Vec::new(),
        stderr: None,
    };
    let mut keep_out: Vec<PathBuf> = checkouts.iter().map(|c| c.path.clone()).collect();
    keep_out.extend(checkouts.iter().map(|c| c.clone.path().to_path_buf()));
    keep_out.push(out.clone());
    for scenario in scenarios {
        // The step files of each checkout, head first; `None` when the scenario could not run.
        let mut written: Vec<Option<Vec<(String, String)>>> = Vec::new();
        for (checkout, built) in checkouts.iter().zip(&builds) {
            let ctx = Context {
                checkout,
                built,
                keep_out: &keep_out,
                out: &out,
                caller_home,
                deps,
            };
            let mut files = Vec::new();
            let ran = match run_scenario(scenario.scenario(), &ctx, &mut result.stdout, &mut files)
            {
                Ok(true) => true,
                Ok(false) => {
                    result.code = 1;
                    true
                }
                Err(reason) => {
                    result.code = 1;
                    result.stdout.push(format!(
                        "ERROR {}/{}: {reason}",
                        scenario.scenario().name,
                        checkout.label
                    ));
                    false
                }
            };
            written.push(ran.then_some(files));
        }
        if let [Some(head), Some(base)] = &written[..] {
            let dir = out.join(&scenario.scenario().name);
            let diff = unified_diff(base, head);
            if let Err(reason) = deps.store.write(&dir, "diff.txt", &diff) {
                result.code = 1;
                result.stdout.push(format!("ERROR diff.txt: {reason}"));
            }
        }
    }
    result.stdout.push(format!("evidence: {}", out.display()));
    result
}

/// Builds every checkout; a failure is the run's outcome (exit 3, with its log in `--out`).
fn build_all(
    checkouts: &[Checkout],
    out: &Path,
    caller_home: &str,
    deps: &RunDeps<'_>,
) -> Result<Vec<BuiltBinaries>, RunOutcome> {
    let mut builds = Vec::new();
    for checkout in checkouts {
        let result = deps.builder.build(checkout.clone.path());
        let after = checkout.clone.state(&checkout.commit);
        let file = if checkout.label == "head" {
            "build.log"
        } else {
            "build-base.log"
        };
        // A build that changed the clone ends the run, whether it succeeded or not (exit 4).
        let tampered = !after.is_ok_and(|after| unchanged(&checkout.before, &after));
        let log = match &result {
            Ok(_) => "the build succeeded\n",
            Err(failure) => failure.0.as_str(),
        };
        if tampered || result.is_err() {
            let log = normalize_log(log, checkout, caller_home, deps);
            let _ = deps.store.write(out, file, &log);
        }
        let (code, line) = if tampered {
            (4, "the clone changed during the build".to_owned())
        } else if result.is_err() {
            (
                3,
                format!(
                    "the build of the {} failed; see {}",
                    checkout.label,
                    out.join(file).display()
                ),
            )
        } else {
            builds.extend(result.ok());
            continue;
        };
        return Err(RunOutcome {
            code,
            stdout: Vec::new(),
            stderr: Some(format!("qa: {line}")),
        });
    }
    Ok(builds)
}

/// The build log without a machine path: the clone as `{repo}`, the places the build's
/// environment names, and the home as `~`.
fn normalize_log(log: &str, checkout: &Checkout, caller_home: &str, deps: &RunDeps<'_>) -> String {
    let mut replacements = vec![
        (
            checkout.clone.path().display().to_string(),
            "{repo}".to_owned(),
        ),
        (checkout.path.display().to_string(), "{repo}".to_owned()),
    ];
    replacements.extend(deps.builder.log_paths());
    replacements.push((caller_home.to_owned(), "~".to_owned()));
    Normalizer { replacements }.apply(log)
}

/// Every precondition that needs no build: the commits, the checkouts' state, `--out`.
fn preflight(
    request: &RunRequest,
    scenarios: &[ValidatedScenario],
    deps: &RunDeps<'_>,
) -> Result<(Vec<Target>, PathBuf), Refusal> {
    let mut named = vec![("--repo", "head", &request.repo, &request.commit)];
    if let Some((path, commit)) = &request.base {
        named.push(("--base", "base", path, commit));
    }
    let mut checkouts = Vec::new();
    for (flag, label, path, commit) in named {
        let refuse = |reason: &str| Refusal::new(format!("{flag}: {reason}"));
        if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(refuse("the commit must be the full 40 hexadecimal digits"));
        }
        let head = deps.workspace.head(path).map_err(|r| refuse(&r))?;
        if !head.eq_ignore_ascii_case(commit) {
            return Err(refuse("HEAD is not the commit given"));
        }
        let dirty = deps.workspace.status(path).map_err(|r| refuse(&r))?;
        if dirty.iter().any(|line| !is_qa_path(line)) {
            return Err(refuse("the checkout has uncommitted changes"));
        }
        let path = deps.fs.canonicalize(path).map_err(|r| refuse(&r))?;
        checkouts.push(Target {
            label,
            path,
            commit: commit.to_ascii_lowercase(),
        });
    }
    let out = deps
        .workspace
        .resolve_out(&checkouts[0].path, &request.out)
        .map_err(|r| Refusal::new(format!("--out: {r}")))?;
    for scenario in scenarios {
        for checkout in &checkouts {
            let dir = evidence_dir(&out, &scenario.scenario().name, checkout.label);
            if deps.store.exists(&dir) {
                return Err(Refusal::new(format!(
                    "--out already holds results for scenario {} on the {}",
                    quote(&scenario.scenario().name),
                    checkout.label
                )));
            }
        }
    }
    Ok((checkouts, out))
}

/// A `git status --porcelain=v1 -z --no-renames` entry (`XY path`) for a path where QA works.
fn is_qa_path(line: &str) -> bool {
    let path = line.get(3..).unwrap_or("");
    path.starts_with(".fogon/reviews/") || path.starts_with(".fogon/tmp/")
}

/// Writes `<out>/<name>.evidence.md`: the source, each scenario file of the run and each file
/// the run wrote under `--out`, in path order, each in a fence longer than any backtick run in it.
fn write_bundle(
    request: &RunRequest,
    checkouts: &[Checkout],
    out: &Path,
    recording: &Recording<'_>,
    deps: &RunDeps<'_>,
) -> Result<(), String> {
    let name = out
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("--out has no name")?;
    let mut text = String::from("# QA evidence\n\n");
    for checkout in checkouts {
        let (url, branch, commit) = checkout.source();
        let _ = writeln!(text, "- {}: {url} {branch} {commit}", checkout.label);
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for file in &request.scenarios {
        let body = deps
            .fs
            .canonicalize(file)
            .and_then(|real| deps.fs.read_scenario(&real, MAX_SCENARIO_BYTES))
            .unwrap_or_else(|reason| format!("(unreadable: {reason})"));
        files.push((file.display().to_string(), body));
    }
    let mut written: Vec<(String, String)> = recording
        .written
        .borrow()
        .iter()
        .filter_map(|(path, body)| {
            let rel = path.strip_prefix(out).ok()?;
            Some((rel.display().to_string(), body.clone()))
        })
        .collect();
    written.sort();
    files.extend(written);
    for (path, body) in files {
        let longest = body
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat((longest + 1).max(3));
        let _ = write!(text, "\n### {path}\n\n{fence}\n{body}");
        if !body.ends_with('\n') {
            text.push('\n');
        }
        let _ = writeln!(text, "{fence}");
    }
    if text.len() > BUNDLE_CAP {
        let mut cut = BUNDLE_CAP;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n[truncated]\n");
    }
    deps.store.write(out, &format!("{name}.evidence.md"), &text)
}

fn evidence_dir(out: &Path, scenario: &str, label: &str) -> PathBuf {
    out.join(scenario).join(label)
}

/// The programs a scenario names must be executables of the build, never anything else.
///
/// # Errors
/// A [`Refusal`] naming the scenario and the field.
pub fn check_programs(scenario: &Scenario, built: &BuiltBinaries) -> Result<(), Refusal> {
    let refuse = |field: String| {
        Refusal::new(format!(
            "scenario {}: {field}: not an executable of the build",
            quote(&scenario.name)
        ))
    };
    for (link, target) in &scenario.path_links {
        if built.get(target).is_none() {
            return Err(refuse(format!("path_links.{}", quote(link))));
        }
    }
    for (i, step) in scenario.steps.iter().enumerate() {
        if step.run.first().is_none_or(|p| built.get(p).is_none()) {
            return Err(refuse(format!("steps[{i}].run[0]")));
        }
    }
    Ok(())
}

struct Context<'a> {
    checkout: &'a Checkout,
    built: &'a BuiltBinaries,
    /// Where the temporary directory must never be: the checkouts and `--out`.
    keep_out: &'a [PathBuf],
    out: &'a Path,
    caller_home: &'a str,
    deps: &'a RunDeps<'a>,
}

/// What a scenario needs while its steps run. Dropping it stops the emulator, then removes the
/// temporary directory.
struct Prepared {
    /// Held for its `Drop`; declared before `sandbox` so it stops first.
    _emulator: Option<Box<dyn Emulator>>,
    sandbox: Box<dyn Sandbox>,
    values: PlaceholderValues,
    normalizer: Normalizer,
    dir: PathBuf,
    /// The emulator's Unix socket, when it listens on one.
    socket: Option<PathBuf>,
}

/// The temporary directory with its files, the emulator and the values of the placeholders.
fn prepare(scenario: &Scenario, ctx: &Context<'_>) -> Result<Prepared, String> {
    let checkout = ctx.checkout;
    let sandbox = ctx.deps.workspace.sandbox()?;
    if ctx.keep_out.iter().any(|p| sandbox.root().starts_with(p)) {
        return Err("the temporary directory is inside a checkout or --out".to_owned());
    }
    for file in &scenario.files {
        let mode = file
            .mode
            .as_deref()
            .and_then(|m| u32::from_str_radix(m, 8).ok());
        sandbox.copy_in(&checkout.path, &file.from, &file.to, mode)?;
    }
    for repo in &scenario.repos {
        sandbox.init_repo(&repo.at, &repo.origin)?;
    }
    for (name, target) in &scenario.path_links {
        let built = ctx
            .built
            .get(target)
            .ok_or("path_links: not in the build")?;
        sandbox.link(name, built)?;
    }
    if let Some(provider) = &scenario.emulators.provider {
        // Not a server: the stand-in reads its script next to itself (FOGO-54).
        sandbox.copy_in(&checkout.path, &provider.script, PROVIDER_SCRIPT, None)?;
    }
    let emulator = match &scenario.emulators.multica {
        None => None,
        Some(multica) => {
            let program = ctx
                .built
                .get(MULTICA_EMULATOR)
                .ok_or("the build has no fogon-multica-emulator")?;
            let seed = sandbox.source(&checkout.path, &multica.seed)?;
            Some(
                ctx.deps
                    .runner
                    .start_multica(program, &seed, sandbox.run_dir())?,
            )
        }
    };
    let tmp = sandbox.root().display().to_string();
    let values = PlaceholderValues {
        home: format!("{tmp}/home"),
        tmp: tmp.clone(),
        multica_url: emulator
            .as_ref()
            .map_or_else(String::new, |e| e.url().to_owned()),
        multica_token: emulator
            .as_ref()
            .map_or_else(String::new, |e| e.token().to_owned()),
    };
    let socket = emulator
        .as_ref()
        .and_then(|e| e.socket())
        .map(Path::to_path_buf);
    // The socket path is replaced first: it may be inside `{tmp}`, and it is not shown.
    let socket_text = socket.as_ref().map(|s| s.display().to_string());
    let normalizer = Normalizer {
        replacements: socket_text
            .into_iter()
            .map(|path| (path, "{multica.socket}".to_owned()))
            .chain([
                (values.multica_token.clone(), "{multica.token}".to_owned()),
                (tmp.clone(), "{tmp}".to_owned()),
                (
                    checkout.clone.path().display().to_string(),
                    "{repo}".to_owned(),
                ),
                (checkout.path.display().to_string(), "{repo}".to_owned()),
                (ctx.caller_home.to_owned(), "~".to_owned()),
            ])
            .collect(),
    };
    Ok(Prepared {
        _emulator: emulator,
        sandbox,
        values,
        normalizer,
        dir: evidence_dir(ctx.out, &scenario.name, checkout.label),
        socket,
    })
}

/// Runs one scenario on one checkout. `Ok(true)` when every step passed or is evidence.
fn run_scenario(
    scenario: &Scenario,
    ctx: &Context<'_>,
    lines: &mut Vec<String>,
    files: &mut Vec<(String, String)>,
) -> Result<bool, String> {
    let checkout = ctx.checkout;
    let prepared = prepare(scenario, ctx)?;
    let mut records: Vec<StepRecord> = Vec::new();
    let mut stopped = false;
    for (index, step) in scenario.steps.iter().enumerate() {
        let record = if stopped {
            StepRecord {
                name: step.name.clone(),
                status: StepStatus::Skipped,
                exit: None,
                duration_ms: 0,
                failed_expectations: Vec::new(),
            }
        } else {
            let spec = step_spec(scenario, index, &prepared, ctx);
            let (record, file) = run_step(step, index, &spec, &prepared, ctx)?;
            files.push(file);
            stopped = record.status == StepStatus::Timeout;
            record
        };
        lines.push(format!(
            "{} {}/{}: {}",
            record.status.label(),
            scenario.name,
            checkout.label,
            record.name
        ));
        for missed in &record.failed_expectations {
            lines.push(format!("  {missed}"));
        }
        records.push(record);
    }
    let all_ok = records.iter().all(|r| r.status.is_ok());
    let summary = ScenarioSummary {
        scenario: scenario.name.clone(),
        checkout: checkout.label.to_owned(),
        commit: checkout.commit.clone(),
        steps: records,
        source: checkout.source(),
    };
    ctx.deps
        .store
        .write(&prepared.dir, "summary.json", &summary_json(&summary))?;
    Ok(all_ok)
}

/// Runs one step (or records why it was refused), writes its evidence file and returns its record.
fn run_step(
    step: &Step,
    index: usize,
    spec: &Result<StepSpec, String>,
    prepared: &Prepared,
    ctx: &Context<'_>,
) -> Result<(StepRecord, (String, String)), String> {
    let (outcome, status, missed) = match spec {
        Ok(spec) => {
            let outcome = ctx.deps.runner.run(spec);
            let (status, missed) = classify(step.expect.as_ref(), &outcome);
            (outcome, status, missed)
        }
        Err(reason) => {
            let outcome = StepOutcome {
                exit: ExitKind::Code(-1),
                stdout: String::new(),
                stderr: format!("step refused: {reason}"),
                duration_ms: 0,
            };
            (
                outcome,
                StepStatus::Fail,
                vec![format!("step refused: {reason}")],
            )
        }
    };
    let cwd = step
        .cwd
        .as_deref()
        .map_or("{tmp}".to_owned(), |c| format!("{{tmp}}/{c}"));
    let text = evidence_text(&step.run, &cwd, &outcome, &prepared.normalizer);
    let file = format!("{:02}-{}.txt", index + 1, slug(&step.name));
    ctx.deps.store.write(&prepared.dir, &file, &text)?;
    let record = StepRecord {
        name: step.name.clone(),
        status,
        exit: match outcome.exit {
            ExitKind::Code(code) => Some(code),
            _ => None,
        },
        duration_ms: outcome.duration_ms,
        failed_expectations: missed,
    };
    Ok((record, (file, text)))
}

fn step_spec(
    scenario: &Scenario,
    index: usize,
    prepared: &Prepared,
    ctx: &Context<'_>,
) -> Result<StepSpec, String> {
    let (sandbox, values) = (prepared.sandbox.as_ref(), &prepared.values);
    let step = &scenario.steps[index];
    let cwd = match &step.cwd {
        Some(cwd) => sandbox.dir(cwd)?,
        None => sandbox.root().to_path_buf(),
    };
    let program = step
        .run
        .first()
        .and_then(|name| ctx.built.get(name))
        .ok_or("not an executable of the build")?
        .to_path_buf();
    let mut env = vec![
        (
            "PATH".to_owned(),
            format!("{}/bin:{SYSTEM_PATH}", values.tmp),
        ),
        ("HOME".to_owned(), values.home.clone()),
        (
            "FOGON_TEST_CREDENTIAL_STORE".to_owned(),
            format!("{}/keychain", values.tmp),
        ),
    ];
    // The sandbox home is scenario-writable: no git configuration is read from it or the system.
    env.push(("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()));
    env.push(("GIT_CONFIG_GLOBAL".to_owned(), "/dev/null".to_owned()));
    if step.tty {
        env.push(("TERM".to_owned(), TERM.to_owned()));
    }
    env.extend(
        scenario
            .env
            .iter()
            .map(|(key, value)| (key.clone(), render(value, values))),
    );
    // After the scenario's own `env`, and validation refuses that name there: only the runner
    // sets it.
    if let Some(socket) = &prepared.socket {
        env.push((MULTICA_SOCKET_ENV.to_owned(), socket.display().to_string()));
    }
    Ok(StepSpec {
        program,
        args: step.run[1..].iter().map(|a| render(a, values)).collect(),
        cwd,
        env,
        timeout: Duration::from_secs(u64::from(step.timeout_s.unwrap_or(DEFAULT_TIMEOUT_S))),
        tty: step.tty,
        input: step
            .input
            .iter()
            .map(|input| match input {
                Input::Line(line) => InputLine {
                    wait_for: None,
                    line: render(line, values),
                },
                Input::Wait(wait) => InputLine {
                    wait_for: wait.wait_for.as_deref().map(|text| render(text, values)),
                    line: render(&wait.line, values),
                },
            })
            .collect(),
        interrupt_after: step.interrupt_after_ms.map(Duration::from_millis),
    })
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `summary.json`: scenario, checkout, commit and one entry per step.
fn summary_json(summary: &ScenarioSummary) -> String {
    let steps: Vec<String> = summary
        .steps
        .iter()
        .map(|step| {
            let failed: Vec<String> = step
                .failed_expectations
                .iter()
                .map(|m| json_string(m))
                .collect();
            format!(
                "    {{\"name\": {}, \"result\": {}, \"exit\": {}, \"duration_ms\": {}, \"failed_expectations\": [{}]}}",
                json_string(&step.name),
                json_string(&step.status.label().to_ascii_lowercase()),
                step.exit.map_or("null".to_owned(), |e| e.to_string()),
                step.duration_ms,
                failed.join(", ")
            )
        })
        .collect();
    let (url, branch, commit) = &summary.source;
    format!(
        "{{\n  \"scenario\": {},\n  \"checkout\": {},\n  \"commit\": {},\n  \"source\": {{\"url\": {}, \"branch\": {}, \"commit\": {}}},\n  \"steps\": [\n{}\n  ]\n}}\n",
        json_string(&summary.scenario),
        json_string(&summary.checkout),
        json_string(&summary.commit),
        json_string(url),
        json_string(branch),
        json_string(commit),
        steps.join(",\n")
    )
}
