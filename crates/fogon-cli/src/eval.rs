//! `fogon eval check` and `fogon eval grade`: brigade evals that spend no tokens (D48).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::evals::application::{
    RunOptions, SuiteSource, check_suite, compare_records, grade_record, run_case,
};
use fogon_core::evals::domain::{
    Card, Case, CaseComparison, CaseGrade, Comparison, Direction, Judgment, RunRecord,
    ScriptedAgent, SideRate, Verdict, case_summary, percent_delta, printable,
};
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{
    FsRecordSink, FsSuite, FsWorkspace, ScriptedAgentRunner, read_brigade, read_record,
    read_records,
};
use fogon_yaml::YamlCaseParser;

use crate::eval_judge::JudgeArgs;
use crate::say;

/// The `fogon eval` subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum EvalCommand {
    /// Validate the eval suite: cases, fixtures, rubric and committed records.
    ///
    /// Prints `evals: ok (...)` and exits 0, or one line per problem and exits 1. Exit code 2 when a
    /// directory cannot be read.
    Check {
        /// The evals directory.
        #[arg(long, value_name = "DIR", default_value = "evals")]
        evals: PathBuf,
        /// The role pack (`<role>/ROLE.md`).
        #[arg(long, value_name = "DIR", default_value = "roles")]
        roles: PathBuf,
        /// The workflow template.
        #[arg(
            long,
            value_name = "FILE",
            default_value = "templates/workflow/brigade.json"
        )]
        workflow: PathBuf,
    },
    /// Grade run records against the expectations of their cases, by effects.
    ///
    /// Exit code 0 when every record passes, 1 when any fails, 2 on an unreadable or invalid record.
    Grade {
        /// Run record files (JSON).
        #[arg(required = true, value_name = "RECORD")]
        records: Vec<PathBuf>,
        /// The evals directory.
        #[arg(long, value_name = "DIR", default_value = "evals")]
        evals: PathBuf,
        /// A `factory.yaml` whose prices and billing the cost uses (default prices without it).
        #[arg(long, value_name = "FILE")]
        factory: Option<PathBuf>,
        /// Print the grades as JSON.
        #[arg(long)]
        json: bool,
        /// Grade the rubric's `judge` criteria with the pinned grader model, on real-run records.
        ///
        /// Spends tokens: it shows the plan and the most it may spend, and asks on the terminal
        /// (`/dev/tty`) before it starts. Type it yourself in a plain terminal, from the
        /// repository root, after `fogon eval setup`: it refuses inside an agent session. The
        /// records are never changed: judged copies go to `--out`. Judgments are signals and never
        /// change PASS or FAIL. Exit code 0 when every call answered, 1 when any judgment is
        /// ungraded, 2 when refused or interrupted.
        #[arg(long)]
        judge: bool,
        /// With `--judge`: where the judged copies go (default `evals/runs/judged-<run id>`).
        #[arg(long, value_name = "DIR", requires = "judge")]
        out: Option<PathBuf>,
    },
    /// Compare a baseline and a candidate directory of run records, case by case.
    ///
    /// Judgments are compared only like with like: both sides judged by the same grader model,
    /// rubric version and prompt version, or the comparison is refused.
    ///
    /// Prints, in this order: what was tested (with `--card`), the card's verdict, one line per
    /// case saying who did better, and the details (every number of the comparison).
    ///
    /// With `--card <E-NNN-name.md>` the verdict is the card's own decision rule, read from the
    /// `fogon: experiment-rule` block of its "Decision rule" section, checked line by line (see
    /// docs/experiments/README.md). A card with no such block gets no verdict; a malformed block is
    /// an error (exit code 2) naming the card and the field.
    ///
    /// Refuses (exit code 2) when the sides differ in a suite input that is not under test. Exit
    /// code 1 when the aggregate pass rate is worse (the card does not change it).
    Compare {
        /// Directory of baseline records (`*.json`).
        #[arg(value_name = "BASELINE")]
        baseline: PathBuf,
        /// Directory of candidate records (`*.json`).
        #[arg(value_name = "CANDIDATE")]
        candidate: PathBuf,
        /// The evals directory.
        #[arg(long, value_name = "DIR", default_value = "evals")]
        evals: PathBuf,
        /// The experiment card (`docs/experiments/E-NNN-name.md`) whose rule gives the verdict.
        #[arg(long, value_name = "CARD")]
        card: Option<PathBuf>,
    },
    /// Prepare real eval runs: store the Claude Code token in the system keychain and build the
    /// eval container image `fogon-eval:<tag>` from `evals/harness/Dockerfile`.
    ///
    /// Type it yourself in a plain terminal: it refuses inside an agent session, and the token is
    /// read from `/dev/tty` with no echo. It builds the image (the first build takes minutes),
    /// then proves with a smoke check that the container sees no credential or socket. Run it
    /// from the repository root. Exit code 0 when ready, 2 on any refusal or failure.
    Setup(crate::eval_setup::SetupArgs),
    /// Run the brigade's cases with the real provider, baseline against candidate, and compare.
    ///
    /// Spends tokens: it shows the plan and the most it may spend, and asks on the terminal
    /// (`/dev/tty`) before it starts; only `y` or `yes` goes on. Type it yourself in a plain
    /// terminal, from the repository root, after `fogon eval setup`: it refuses inside an agent
    /// session. The whole invocation is capped at 50,000,000 tokens (D86). Ctrl-C stops the running
    /// container and starts nothing more. Exit code 0 when no pair regressed, 1 when one did or a
    /// run did not complete, 2 when refused or interrupted.
    Run(crate::eval_run::RunArgs),
    /// The eval container's entrypoint. Only runs inside the container.
    #[command(hide = true)]
    ContainerTurn {
        /// Run the preflight and stop.
        #[arg(long)]
        preflight_only: bool,
        /// A grader call: no role is installed, and the mount must hold only the grader's config.
        #[arg(long)]
        grader: bool,
        /// The arguments of Claude Code's turn, passed on untouched.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Replay the scripted agents end to end: no provider, no tokens.
    ///
    /// Each case is materialized in a temporary run directory, its scripted agent runs against the
    /// `multica` and `gh` stand-ins and `git`, the effects are collected into a record under
    /// `--out`, and the record is graded. Exit code 0 when every case passes, 1 when any fails,
    /// 2 on invalid input.
    Replay {
        /// A case to replay (repeatable); all cases with a scripted agent when absent.
        #[arg(long = "case", value_name = "ID")]
        cases: Vec<String>,
        /// The evals directory.
        #[arg(long, value_name = "DIR", default_value = "evals")]
        evals: PathBuf,
        /// The role pack (`<role>/ROLE.md`).
        #[arg(long, value_name = "DIR", default_value = "roles")]
        roles: PathBuf,
        /// The workflow template.
        #[arg(
            long,
            value_name = "FILE",
            default_value = "templates/workflow/brigade.json"
        )]
        workflow: PathBuf,
        /// Where the records are written.
        #[arg(long, value_name = "DIR", default_value = "evals/runs")]
        out: PathBuf,
        /// Keep the run directories and print their paths.
        #[arg(long)]
        keep: bool,
    },
}

/// What `fogon eval replay` was asked.
struct ReplayArgs<'a> {
    cases: &'a [String],
    evals: &'a Path,
    roles: &'a Path,
    workflow: &'a Path,
    out: &'a Path,
    keep: bool,
}

/// The agent CLI emulator, next to the `fogon` binary.
pub(crate) fn emulator() -> Result<PathBuf, String> {
    let hint = "fogon-agent-cli-emulator not found next to fogon (cargo build -p fogon-agent-cli-emulator)";
    let exe = std::env::current_exe().map_err(|_| hint.to_owned())?;
    let found = exe
        .parent()
        .map(|dir| dir.join("fogon-agent-cli-emulator"))
        .filter(|path| path.is_file());
    found.ok_or_else(|| hint.to_owned())
}

/// The cases to replay and their scripted agents.
fn replay_plan(
    suite: &FsSuite<YamlCaseParser>,
    wanted: &[String],
) -> Result<Vec<(Case, ScriptedAgent)>, String> {
    let scripted = suite.scripted().map_err(|e| e.to_string())?;
    let ids: Vec<String> = if wanted.is_empty() {
        suite
            .cases()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|c| c.name)
            .filter(|name| scripted.contains(name))
            .collect()
    } else {
        wanted.to_vec()
    };
    let mut plan = Vec::new();
    for id in ids {
        let case = suite.case(&id)?;
        let agent = suite
            .scripted_agent(&id)
            .map_err(|e| format!("{}: no usable scripted agent: {e}", printable(&id)))?;
        if let Some(problem) = agent.problems().first() {
            return Err(format!("scripted/{}: {problem}", printable(&id)));
        }
        plan.push((case, agent));
    }
    Ok(plan)
}

fn replay(out: &mut dyn Write, err: &mut dyn Write, args: &ReplayArgs<'_>) -> ExitCode {
    let invalid = |err: &mut dyn Write, reason: &str| {
        say(err, &safe(&format!("error: {reason}")));
        ExitCode::from(2)
    };
    let emulator = match emulator() {
        Ok(path) => path,
        Err(reason) => return invalid(err, &reason),
    };
    if let Err(reason) = read_brigade(args.roles, args.workflow) {
        return invalid(err, &format!("cannot read the brigade: {reason}"));
    }
    let suite = FsSuite::new(args.evals, YamlCaseParser);
    let (plan, rubric) =
        match replay_plan(&suite, args.cases).and_then(|p| Ok((p, suite.rubric()?))) {
            Ok(pair) => pair,
            Err(reason) => return invalid(err, &reason),
        };
    let workspace = match FsWorkspace::new(args.evals, args.roles, args.workflow, emulator) {
        Ok(workspace) => workspace,
        Err(reason) => return invalid(err, &reason),
    };
    let sink = FsRecordSink::new(args.out);
    let options = RunOptions {
        rubric_version: rubric.version,
        keep: args.keep,
        ..RunOptions::default()
    };
    let (mut passed, mut failed) = (0, 0);
    for (case, agent) in plan {
        let runner =
            ScriptedAgentRunner::new(args.evals, BTreeMap::from([(case.id.clone(), agent)]));
        let outcome = match run_case(&workspace, &runner, &sink, &case, &options) {
            Ok(outcome) => outcome,
            Err(reason) => return invalid(err, &format!("{}: {reason}", case.id)),
        };
        match grade_record(&suite, &outcome.record, &CostRules::default()) {
            Ok(grade) => {
                print_grade(out, &grade);
                if grade.passed {
                    passed += 1;
                } else {
                    failed += 1;
                }
            }
            Err(reason) => return invalid(err, &format!("{}: {reason}", case.id)),
        }
        if let Some(kept) = outcome.kept {
            say(out, &safe(&format!("  kept: {kept}")));
        }
    }
    say(
        out,
        &format!(
            "replay: {} cases, {passed} passed, {failed} failed",
            passed + failed
        ),
    );
    ExitCode::from(u8::from(failed > 0))
}

/// Runs an eval subcommand.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn fogon_core::factory::application::CredentialStore,
    command: EvalCommand,
) -> ExitCode {
    match command {
        EvalCommand::Setup(args) => crate::eval_setup::setup(out, err, store, &args),
        EvalCommand::Run(args) => crate::eval_run::run(out, err, store, &args),
        EvalCommand::ContainerTurn {
            preflight_only,
            grader,
            args,
        } => crate::eval_setup::container_turn(out, err, preflight_only, grader, &args),
        EvalCommand::Check {
            evals,
            roles,
            workflow,
        } => check(out, err, &evals, &roles, &workflow),
        EvalCommand::Grade {
            records,
            evals,
            factory,
            json,
            judge,
            out: judged_out,
        } => {
            if judge {
                return crate::eval_judge::judge(
                    out,
                    err,
                    store,
                    &crate::eval_judge::JudgeArgs {
                        records: &records,
                        evals: &evals,
                        factory: factory.as_deref(),
                        json,
                        out: judged_out.as_deref(),
                    },
                );
            }
            let args = GradeArgs {
                evals: &evals,
                records: &records,
                factory: factory.as_deref(),
                json,
            };
            grade(out, err, &args)
        }
        EvalCommand::Compare {
            baseline,
            candidate,
            evals,
            card,
        } => compare(out, err, &evals, &[&baseline, &candidate], card.as_deref()),
        EvalCommand::Replay {
            cases,
            evals,
            roles,
            workflow,
            out: dir,
            keep,
        } => replay(
            out,
            err,
            &ReplayArgs {
                cases: &cases,
                evals: &evals,
                roles: &roles,
                workflow: &workflow,
                out: &dir,
                keep,
            },
        ),
    }
}

/// What `fogon eval grade` was asked.
struct GradeArgs<'a> {
    evals: &'a Path,
    records: &'a [PathBuf],
    factory: Option<&'a Path>,
    json: bool,
}

/// Grades record files and prints the grades, as `fogon eval grade` does.
pub(crate) fn grade_files(
    out: &mut dyn Write,
    err: &mut dyn Write,
    args: &JudgeArgs<'_>,
    records: &[PathBuf],
) -> ExitCode {
    grade(
        out,
        err,
        &GradeArgs {
            evals: args.evals,
            records,
            factory: args.factory,
            json: args.json,
        },
    )
}

fn check(
    out: &mut dyn Write,
    err: &mut dyn Write,
    evals: &Path,
    roles: &Path,
    workflow: &Path,
) -> ExitCode {
    let brigade = match read_brigade(roles, workflow) {
        Ok(brigade) => brigade,
        Err(reason) => {
            say(err, &format!("evals: cannot read the brigade: {reason}"));
            return ExitCode::from(2);
        }
    };
    let suite = FsSuite::new(evals, YamlCaseParser);
    match check_suite(&suite, &brigade) {
        Err(error) => {
            say(err, &error.to_string());
            ExitCode::from(2)
        }
        Ok(report) if report.problems.is_empty() => {
            say(out, &report.summary());
            ExitCode::SUCCESS
        }
        Ok(report) => {
            for problem in &report.problems {
                say(err, &format!("evals: {problem}"));
            }
            ExitCode::FAILURE
        }
    }
}

fn grade(out: &mut dyn Write, err: &mut dyn Write, args: &GradeArgs<'_>) -> ExitCode {
    let rules = match args.factory {
        None => CostRules::default(),
        Some(path) => match crate::config::load(err, path, &crate::ProcessEnvironment) {
            Some(factory) => CostRules::from_factory(&factory),
            None => return ExitCode::from(2),
        },
    };
    let suite = FsSuite::new(args.evals, YamlCaseParser);
    let mut grades = Vec::new();
    let mut invalid = false;
    for path in args.records {
        let outcome = read_record(path).and_then(|record| grade_record(&suite, &record, &rules));
        match outcome {
            Ok(grade) => grades.push(grade),
            Err(reason) => {
                invalid = true;
                say(err, &safe(&format!("error: {}: {reason}", path.display())));
            }
        }
    }
    if invalid {
        return ExitCode::from(2);
    }
    if args.json {
        match serde_json::to_string_pretty(&grades) {
            // JSON escapes ASCII controls itself; bidi and zero-width characters need the same.
            Ok(text) => say(out, &escape_hidden(&text)),
            Err(error) => {
                say(err, &format!("error: {error}"));
                return ExitCode::from(2);
            }
        }
    } else {
        for grade in &grades {
            print_grade(out, grade);
        }
    }
    ExitCode::from(u8::from(grades.iter().any(|g| !g.passed)))
}

/// Text from a record or a path, made safe for the terminal.
fn safe(text: &str) -> String {
    printable(text)
}

/// Writes the non-ASCII control and format characters of JSON text as `\uXXXX`.
fn escape_hidden(json: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if !c.is_ascii() && fogon_core::evals::domain::is_hidden(c) {
            // Above U+FFFF JSON needs a UTF-16 surrogate pair.
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn compare(
    out: &mut dyn Write,
    err: &mut dyn Write,
    evals: &Path,
    sides: &[&Path; 2],
    card: Option<&Path>,
) -> ExitCode {
    let card = match card.map(read_card).transpose() {
        Ok(card) => card,
        Err(reason) => {
            say(err, &safe(&format!("error: {reason}")));
            return ExitCode::from(2);
        }
    };
    let records = read_records(sides[0]).and_then(|b| Ok((b, read_records(sides[1])?)));
    let (before, after) = match records {
        Ok(pair) => pair,
        Err(reason) => {
            say(err, &safe(&format!("error: {reason}")));
            return ExitCode::from(2);
        }
    };
    let stale = stale_case_versions(evals, before.iter().chain(&after));
    if let Some(warning) = &stale {
        say(err, &safe(warning));
    }
    let suite = FsSuite::new(evals, YamlCaseParser);
    match compare_records(&suite, before, after, &CostRules::default()) {
        Ok(comparison) => {
            if let Some(warning) = &stale {
                say(out, &safe(warning));
                say(out, "");
            }
            print_report(out, &suite, &comparison, card.as_ref(), sides);
            ExitCode::from(u8::from(comparison.regressions > 0))
        }
        Err(reason) => {
            say(err, &safe(&format!("error: {reason}")));
            ExitCode::from(2)
        }
    }
}

/// A warning when some records ran another version of their case than the one in `evals`: `compare` grades them
/// again against the given cases, so their numbers are not the ones the run produced. Records without a real blob
/// (the hand-made ones under `evals/records/`) and cases whose file cannot be hashed are not checked.
fn stale_case_versions<'a>(
    evals: &Path,
    records: impl Iterator<Item = &'a RunRecord>,
) -> Option<String> {
    let mut current: BTreeMap<String, Option<String>> = BTreeMap::new();
    let (mut checked, mut stale) = (0_usize, BTreeSet::new());
    let mut stale_records = 0_usize;
    for record in records {
        let blob = &record.inputs.case_blob;
        if blob.len() != 40 || !blob.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let now = current.entry(record.case.clone()).or_insert_with(|| {
            git_blob(&evals.join("cases").join(format!("{}.yaml", record.case)))
        });
        let Some(now) = now else { continue };
        checked += 1;
        if now != blob {
            stale_records += 1;
            stale.insert(record.case.clone());
        }
    }
    if stale.is_empty() {
        return None;
    }
    Some(format!(
        "WARNING: {stale_records} of {checked} records ran another version of their case than the one in {} \
         ({}): they are graded again against today's case, so their numbers differ from the run's. To reproduce \
         the run, pass --evals with the cases of the commit that ran it (git archive <commit> evals | tar -x -C <dir>).",
        evals.display(),
        stale.into_iter().collect::<Vec<_>>().join(", ")
    ))
}

/// The git blob id of `path` (`git hash-object`), or `None` when git cannot hash it.
fn git_blob(path: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("hash-object")
        .arg("--")
        .arg(path)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Reads and parses a card; the error names the card.
fn read_card(path: &Path) -> Result<Card, String> {
    let shown = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("card {shown}: {e}"))?;
    Card::parse(&text).map_err(|reason| format!("card {shown}: {reason}"))
}

const WIDTH: usize = 100;

/// `label` and `text` wrapped at [`WIDTH`], the continuation lines under the text.
fn wrapped(label: &str, text: &str) -> Vec<String> {
    let indent = " ".repeat(label.len());
    let mut lines: Vec<String> = Vec::new();
    let mut line = label.to_owned();
    for word in text.split_whitespace() {
        if line.len() > indent.len() && line.len() + 1 + word.len() > WIDTH {
            lines.push(std::mem::replace(&mut line, indent.clone()));
        }
        if line.len() > indent.len() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines.push(line);
    lines
}

/// The first `max` characters of `text` cut at a word, with an ellipsis when it was longer.
fn shortened(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max).collect();
    let head = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}...", head.trim_end_matches([',', ';', ':', '.']))
}

/// What was tested, the card's verdict, who did better in each case, then the details.
fn print_report(
    out: &mut dyn Write,
    suite: &dyn SuiteSource,
    comparison: &Comparison,
    card: Option<&Card>,
    sides: &[&Path; 2],
) {
    if let Some(card) = card {
        say(out, &safe(&card.title));
        say(out, "Baseline:  roles/ as on develop (the production pack)");
        for line in wrapped("Candidate: ", &card.change)
            .into_iter()
            .chain(wrapped("Question:  ", &card.hypothesis))
        {
            say(out, &safe(&line));
        }
        say(out, "");
        print_verdict(out, comparison, card);
    } else {
        say(out, &safe(&format!("Baseline:  {}", sides[0].display())));
        say(out, &safe(&format!("Candidate: {}", sides[1].display())));
        say(out, "");
    }
    say(out, "Per case (what it tests -> who did better)");
    for case in &comparison.cases {
        say(
            out,
            &safe(&format!("  {}  {}", case.case, case_summary(case))),
        );
        if let Ok(known) = suite.case(&case.case) {
            say(
                out,
                &safe(&format!("      {}", shortened(&known.description, 100))),
            );
        }
    }
    say(out, "");
    say(out, "Details");
    print_comparison(out, comparison);
}

fn print_verdict(out: &mut dyn Write, comparison: &Comparison, card: &Card) {
    let Some(rule) = &card.rule else {
        say(
            out,
            "VERDICT BY THE CARD'S RULE: no machine-readable rule in the card",
        );
        print_decision(out, card);
        return;
    };
    let verdict = rule.evaluate(comparison);
    say(
        out,
        &format!(
            "VERDICT BY THE CARD'S RULE: keep the {}",
            if verdict.keep_candidate {
                "candidate"
            } else {
                "baseline"
            }
        ),
    );
    let who =
        |l: &fogon_core::evals::domain::RuleLine| if l.main { "main metric" } else { "guard" };
    let mark =
        |l: &fogon_core::evals::domain::RuleLine| if l.passed { "\u{2713}" } else { "\u{2717}" };
    let measured = |l: &fogon_core::evals::domain::RuleLine| format!("{} {}", l.label, l.observed);
    let width = verdict
        .lines
        .iter()
        .map(|l| measured(l).chars().count())
        .max()
        .unwrap_or(0);
    for line in &verdict.lines {
        let note = if line.note.is_empty() {
            String::new()
        } else {
            format!("   {}", line.note)
        };
        say(
            out,
            &safe(&format!(
                "  {} {:<11}  {:<width$}   needed: {}{note}",
                mark(line),
                who(line),
                measured(line),
                line.needed
            )),
        );
    }
    say(out, &format!("  -> {}", verdict.conclusion()));
    print_decision(out, card);
}

fn print_decision(out: &mut dyn Write, card: &Card) {
    if let Some(decision) = &card.decision {
        say(out, &safe(&format!("Card decision: {decision}")));
    }
    say(out, "");
}

pub(crate) fn print_comparison(out: &mut dyn Write, comparison: &Comparison) {
    for case in &comparison.cases {
        print_case(out, case);
    }
    for case in &comparison.unpaired {
        say(out, &format!("only on one side: {case}"));
    }
    if comparison.under_test.is_empty() {
        say(out, "under test: nothing differs in the brigade inputs");
    } else {
        say(
            out,
            &format!("under test: {}", comparison.under_test.join(", ")),
        );
    }
    for rate in &comparison.judged {
        let side = |name: &str, counts: Option<(u32, u32, u32)>| match counts {
            None => format!("not judged on {name}"),
            Some((pass, fail, ungraded)) => {
                let rated = pass + fail;
                let share = if rated == 0 {
                    "n/a".to_owned()
                } else {
                    format!("{pass}/{rated}")
                };
                format!("{share} ({ungraded} ungraded)")
            }
        };
        say(
            out,
            &safe(&format!(
                "judge {}: {} -> {}",
                rate.criterion,
                side("baseline", rate.baseline),
                side("candidate", rate.candidate)
            )),
        );
    }
    print_aggregate(out, comparison);
    say(out, &format!("regressions: {}", comparison.regressions));
    say(out, &format!("improvements: {}", comparison.improvements));
    if comparison.single_sample {
        say(out, "single sample");
    }
}

/// The label of a case whose pass rate differs: a difference is chance unless Fisher says not.
fn noise_label(case: &CaseComparison) -> String {
    if case.trend() == 0 {
        String::new()
    } else if case.significant() {
        format!(" (significant, p={:.3})", case.p_value)
    } else {
        " (within noise)".to_owned()
    }
}

fn percent(fraction: f64) -> String {
    format!("{:.1}%", fraction * 100.0)
}

fn signed_percent(fraction: f64) -> String {
    format!("{:+.1}%", fraction * 100.0)
}

fn side_rate(rate: &SideRate) -> String {
    format!(
        "{}/{} = {} [{}, {}]",
        rate.passed,
        rate.total,
        percent(f64::from(rate.passed) / f64::from(rate.total.max(1))),
        percent(rate.interval.low),
        percent(rate.interval.high)
    )
}

fn pass_verdict(direction: Direction) -> &'static str {
    match direction {
        Direction::Above => "better",
        Direction::Below => "worse",
        Direction::Within => "tie (within noise)",
    }
}

fn metric_verdict(direction: Direction) -> &'static str {
    match direction {
        Direction::Above => "higher",
        Direction::Below => "lower",
        Direction::Within => "tie (within noise)",
    }
}

/// The aggregate pass rate, its paired difference, and tokens, cost and time over all runs; then
/// the cases that passed fewer runs. The verdicts here, not single cases, decide `regressions`.
fn print_aggregate(out: &mut dyn Write, comparison: &Comparison) {
    let pass = &comparison.pass;
    say(
        out,
        &format!(
            "pass rate: baseline {} -> candidate {}",
            side_rate(&pass.baseline),
            side_rate(&pass.candidate)
        ),
    );
    let too_few = if pass.samples.too_few() {
        Some(format!(
            "tie (too few samples: {} cases, {} runs per side)",
            pass.samples.cases, pass.samples.runs
        ))
    } else {
        None
    };
    let difference = match (&too_few, pass.difference) {
        (Some(reason), _) => reason.clone(),
        (None, Some(i)) => format!(
            "[{:+.1}, {:+.1}] points: {}",
            i.low * 100.0,
            i.high * 100.0,
            pass_verdict(pass.verdict())
        ),
        (None, None) => "n/a".to_owned(),
    };
    say(
        out,
        &format!(
            "pass rate difference (candidate - baseline, paired over {} {}, 2-level bootstrap 95%): {difference}",
            pass.cases,
            if pass.cases == 1 { "case" } else { "cases" },
        ),
    );
    for metric in &comparison.metrics {
        let (Some(before), Some(after)) = (metric.baseline, metric.candidate) else {
            continue;
        };
        let change = match (&too_few, metric.change) {
            (Some(reason), _) => format!("change n/a: {reason}"),
            (None, Some(i)) => format!(
                "change [{}, {}]: {}",
                signed_percent(i.low),
                signed_percent(i.high),
                metric_verdict(i.direction())
            ),
            (None, None) => "change n/a".to_owned(),
        };
        say(
            out,
            &format!(
                "median {}, all runs: {before} -> {after}, {change}",
                metric.name
            ),
        );
    }
    let fewer: Vec<&CaseComparison> = comparison.cases.iter().filter(|c| c.trend() < 0).collect();
    if !fewer.is_empty() {
        say(out, "cases with fewer passes (within noise unless marked):");
        for case in fewer {
            say(
                out,
                &format!(
                    "  {}: {}/{} -> {}/{}, p={:.3}{}",
                    case.case,
                    case.baseline.passed,
                    case.baseline.total,
                    case.candidate.passed,
                    case.candidate.total,
                    case.p_value,
                    noise_label(case)
                ),
            );
        }
    }
}

fn print_case(out: &mut dyn Write, case: &CaseComparison) {
    let (b, c) = (&case.baseline, &case.candidate);
    let mark = noise_label(case);
    say(
        out,
        &format!(
            "{}: pass {}/{} -> {}/{}{mark}",
            case.case, b.passed, b.total, c.passed, c.total
        ),
    );
    for (name, before, after) in [
        ("tokens", b.tokens, c.tokens),
        ("turns", b.turns, c.turns),
        ("cost (micro-USD)", b.cost, c.cost),
        ("time (ms)", Some(b.duration_ms), Some(c.duration_ms)),
    ] {
        if let (Some(before), Some(after)) = (before, after) {
            let delta = percent_delta(before, after)
                .map_or_else(|| "n/a".to_owned(), |d| format!("{d:+}%"));
            say(
                out,
                &format!("  median {name}: {before} -> {after} ({delta})"),
            );
        }
    }
    for rate in &case.rubric {
        say(
            out,
            &format!(
                "  rubric {}: {}/{} -> {}/{}",
                rate.criterion,
                rate.baseline.0,
                rate.baseline.1,
                rate.candidate.0,
                rate.candidate.1
            ),
        );
    }
}

fn print_grade(out: &mut dyn Write, grade: &CaseGrade) {
    let label = grade
        .label
        .as_deref()
        .map_or(String::new(), |l| format!(" [{l}]"));
    let verdict = if grade.passed { "PASS" } else { "FAIL" };
    say(out, &safe(&format!("{verdict} {}{label}", grade.case)));
    for failure in &grade.failures {
        say(out, &safe(&format!("  {failure}")));
    }
    for failure in &grade.rubric {
        say(
            out,
            &safe(&format!(
                "  rubric {} (message {}): {}",
                failure.criterion, failure.message, failure.reason
            )),
        );
    }
    if let Some(tokens) = grade.tokens {
        let cost = match &grade.cost {
            Some(cost) => match cost.micro_usd {
                Some(m) => format!("${}.{:06} ({})", m / 1_000_000, m % 1_000_000, cost.basis),
                None => cost.basis.clone(),
            },
            None => "no cost".to_owned(),
        };
        say(
            out,
            &format!(
                "  tokens: input {} output {} cache read {} cache write {}; cost: {cost}",
                tokens.input, tokens.output, tokens.cache_read, tokens.cache_write
            ),
        );
    }
    say(
        out,
        &format!("  turns: {}, time: {} ms", grade.turns, grade.duration_ms),
    );
    print_tool_calls(out, grade);
    if grade.over_budget {
        say(out, "  over budget");
    }
    print_judgments(out, &grade.judgments);
}

/// What the agent did, in order, one call per line; nothing for a record that has no list.
fn print_tool_calls(out: &mut dyn Write, grade: &CaseGrade) {
    if grade.tool_calls.is_empty() {
        return;
    }
    let total = grade.tool_calls.len() + grade.tool_calls_omitted as usize;
    say(out, &format!("  tool calls ({total}):"));
    for (n, call) in grade.tool_calls.iter().enumerate() {
        say(out, &safe(&format!("    {}. {call}", n + 1)));
    }
    if grade.tool_calls_omitted > 0 {
        say(
            out,
            &format!("    ... and {} more", grade.tool_calls_omitted),
        );
    }
}

/// The stored model judgments of a record, and their counts. Never part of PASS or FAIL (F7).
pub(crate) fn print_judgments(out: &mut dyn Write, judgments: &[Judgment]) {
    if judgments.is_empty() {
        return;
    }
    for j in judgments {
        let verdict = match j.verdict {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Ungraded => "ungraded",
        };
        say(
            out,
            &safe(&format!(
                "  judge {} message {}: {verdict}: {}",
                j.criterion, j.message, j.reason
            )),
        );
    }
    let count = |v: Verdict| judgments.iter().filter(|j| j.verdict == v).count();
    say(
        out,
        &format!(
            "  judged: {} pass, {} fail, {} ungraded",
            count(Verdict::Pass),
            count(Verdict::Fail),
            count(Verdict::Ungraded)
        ),
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod tests {
    use clap::Parser;
    use fogon_core::evals::application::ProseGrader;

    use super::EvalCommand;

    #[derive(Parser)]
    struct Wrapper {
        #[command(subcommand)]
        command: EvalCommand,
    }

    #[test]
    fn container_turn_passes_the_graders_arguments_on_unchanged() {
        let prompt = "-judge {x} --max-turns 9 \"quoted\"\n";
        let given = fogon_claude_code::ClaudeCodeGrader.grader_args(prompt, "claude-sonnet-5-5");
        let parsed = Wrapper::try_parse_from(
            ["fogon", "container-turn"]
                .into_iter()
                .map(str::to_owned)
                .chain(given.iter().cloned()),
        )
        .unwrap();
        let EvalCommand::ContainerTurn {
            preflight_only,
            grader,
            args,
        } = parsed.command
        else {
            panic!("not container-turn");
        };
        assert!(grader && !preflight_only);
        assert_eq!(args, given[1..]);
        assert_eq!(args[1], format!(" {prompt}"));
    }
}
