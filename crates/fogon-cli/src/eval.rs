//! `fogon eval check` and `fogon eval grade`: brigade evals that spend no tokens (D48).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::evals::application::{check_suite, compare_records, grade_record};
use fogon_core::evals::domain::{CaseComparison, CaseGrade, Comparison, percent_delta, printable};
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{FsSuite, read_brigade, read_record, read_records};
use fogon_yaml::YamlCaseParser;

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
    },
    /// Compare a baseline and a candidate directory of run records, case by case.
    ///
    /// Refuses (exit code 2) when the sides differ in a suite input that is not under test. Exit
    /// code 1 when a case's pass rate dropped.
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
    },
}

/// Runs an eval subcommand.
pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, command: EvalCommand) -> ExitCode {
    match command {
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
        } => {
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
        } => compare(out, err, &evals, &baseline, &candidate),
    }
}

/// What `fogon eval grade` was asked.
struct GradeArgs<'a> {
    evals: &'a Path,
    records: &'a [PathBuf],
    factory: Option<&'a Path>,
    json: bool,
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
    json.chars()
        .map(|c| {
            if !c.is_ascii() && fogon_core::evals::domain::is_hidden(c) {
                format!("\\u{:04x}", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect()
}

fn compare(
    out: &mut dyn Write,
    err: &mut dyn Write,
    evals: &Path,
    baseline: &Path,
    candidate: &Path,
) -> ExitCode {
    let records = read_records(baseline).and_then(|b| Ok((b, read_records(candidate)?)));
    let (base, cand) = match records {
        Ok(pair) => pair,
        Err(reason) => {
            say(err, &safe(&format!("error: {reason}")));
            return ExitCode::from(2);
        }
    };
    let suite = FsSuite::new(evals, YamlCaseParser);
    match compare_records(&suite, base, cand, &CostRules::default()) {
        Ok(comparison) => {
            print_comparison(out, &comparison);
            ExitCode::from(u8::from(comparison.regressions > 0))
        }
        Err(reason) => {
            say(err, &safe(&format!("error: {reason}")));
            ExitCode::from(2)
        }
    }
}

fn print_comparison(out: &mut dyn Write, comparison: &Comparison) {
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
    say(out, &format!("regressions: {}", comparison.regressions));
    say(out, &format!("improvements: {}", comparison.improvements));
    if comparison.single_sample {
        say(out, "single sample");
    }
}

fn print_case(out: &mut dyn Write, case: &CaseComparison) {
    let (b, c) = (&case.baseline, &case.candidate);
    let mark = match case.trend() {
        -1 => " (regression)",
        1 => " (improvement)",
        _ => "",
    };
    say(
        out,
        &format!(
            "{}: pass {}/{} -> {}/{}{mark}",
            case.case, b.passed, b.total, c.passed, c.total
        ),
    );
    for (name, before, after) in [
        ("tokens", b.tokens, c.tokens),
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
    if grade.over_budget {
        say(out, "  over budget");
    }
}
