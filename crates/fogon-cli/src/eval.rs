//! `fogon eval`: cases graded by the effects of an agent's turn (D48). `check` and `grade` spend no
//! tokens.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::evals::application::{check_suite, grade_record};
use fogon_core::evals::domain::{CaseGrade, Judgment, Verdict, printable};
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{FsSuite, read_record};
use fogon_yaml::YamlCaseParser;

use crate::eval_compare::CompareArgs;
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
    /// Compare two sets of records of the same cases, case by case, on score and cost.
    ///
    /// Run the cases once per side with `fogon eval run --profile <name>` (for example a `lean` and a
    /// `guided` profile, or two models), then compare the two `--out` directories. It spends no
    /// tokens. Exit code 0, or 2 when a record cannot be read or graded.
    Compare(CompareArgs),
    /// Prepare real eval runs: store the Claude Code token in the system keychain and build the
    /// eval container image `fogon-eval:<tag>` from `evals/harness/Dockerfile`.
    ///
    /// Type it yourself in a plain terminal: it refuses inside an agent session, and the token is
    /// read from `/dev/tty` with no echo. It builds the image (the first build takes minutes),
    /// then proves with a smoke check that the container sees no credential or socket. Run it
    /// from the repository root. Exit code 0 when ready, 2 on any refusal or failure.
    Setup(crate::eval_setup::SetupArgs),
    /// Run the cases with the real provider and grade the records.
    ///
    /// Spends tokens: it shows the plan and the most it may spend, and asks on the terminal
    /// (`/dev/tty`) before it starts; only `y` or `yes` goes on. Type it yourself in a plain
    /// terminal, from the repository root, after `fogon eval setup`: it refuses inside an agent
    /// session. The whole invocation is capped at 50,000,000 tokens (D86). Ctrl-C stops the running
    /// container and starts nothing more. Exit code 0 when every run passed, 1 when one failed or did
    /// not complete, 2 when refused or interrupted.
    Run(crate::eval_run::RunArgs),
    /// The eval container's entrypoint. Only runs inside the container.
    #[command(hide = true)]
    ContainerTurn {
        /// Run the preflight and stop.
        #[arg(long)]
        preflight_only: bool,
        /// A grader call: the mount must hold only the grader's config.
        #[arg(long)]
        grader: bool,
        /// The arguments of Claude Code's turn, passed on untouched.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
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

/// Runs an eval subcommand.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn fogon_core::factory::application::CredentialStore,
    command: EvalCommand,
) -> ExitCode {
    match command {
        EvalCommand::Compare(args) => crate::eval_compare::run(out, err, &args),
        EvalCommand::Setup(args) => crate::eval_setup::setup(out, err, store, &args),
        EvalCommand::Run(args) => crate::eval_run::run(out, err, store, &args),
        EvalCommand::ContainerTurn {
            preflight_only,
            grader,
            args,
        } => crate::eval_setup::container_turn(out, err, preflight_only, grader, &args),
        EvalCommand::Check { evals } => check(out, err, &evals),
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

fn check(out: &mut dyn Write, err: &mut dyn Write, evals: &Path) -> ExitCode {
    let suite = FsSuite::new(evals, YamlCaseParser);
    match check_suite(&suite) {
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

pub(crate) fn print_grade(out: &mut dyn Write, grade: &CaseGrade) {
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
