//! `fogon eval compare`: two sets of records of the same cases, side by side, on score and cost
//! (D48, D104). It spends nothing: the records are what a real run left (`fogon eval run`).
//! Changing a harness profile or a model is judged by this, not by a feeling.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_core::evals::application::grade_record;
use fogon_core::evals::domain::{CaseGrade, RunRecord, printable};
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{FsSuite, read_record, read_records};
use fogon_yaml::YamlCaseParser;
use serde::Serialize;

use crate::say;

/// What `fogon eval compare` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct CompareArgs {
    /// The records of the baseline: a directory of `*.json` records, or one record.
    #[arg(value_name = "BASELINE")]
    baseline: PathBuf,
    /// The records of the candidate, in the same form.
    #[arg(value_name = "CANDIDATE")]
    candidate: PathBuf,
    /// The evals directory.
    #[arg(long, value_name = "DIR", default_value = "evals")]
    evals: PathBuf,
    /// A `factory.yaml` whose prices and billing the cost uses (default prices without it).
    #[arg(long, value_name = "FILE")]
    factory: Option<PathBuf>,
    /// Print the comparison as JSON.
    #[arg(long)]
    json: bool,
}

/// What one side did on one case.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Tally {
    /// Records.
    pub(crate) runs: u32,
    /// Records that passed every expectation and the rubric.
    pub(crate) passed: u32,
    /// Tokens of all the records (all four counters).
    pub(crate) tokens: u64,
    /// Micro-USD of the records that have a price; `None` when none has.
    pub(crate) micro_usd: Option<u64>,
}

impl Tally {
    fn add(&mut self, grade: &CaseGrade) {
        self.runs += 1;
        self.passed += u32::from(grade.passed);
        if let Some(t) = grade.tokens {
            self.tokens = self
                .tokens
                .saturating_add(t.input + t.output + t.cache_read + t.cache_write);
        }
        if let Some(m) = grade.cost.as_ref().and_then(|c| c.micro_usd) {
            self.micro_usd = Some(self.micro_usd.unwrap_or(0).saturating_add(m));
        }
    }

    fn mean_tokens(&self) -> u64 {
        self.tokens / u64::from(self.runs.max(1))
    }

    fn mean_usd(&self) -> Option<u64> {
        self.micro_usd.map(|m| m / u64::from(self.runs.max(1)))
    }
}

/// One case on both sides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Row {
    pub(crate) case: String,
    pub(crate) baseline: Tally,
    pub(crate) candidate: Tally,
}

/// The comparison: a row per case, and what made it unfair when something did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Comparison {
    pub(crate) baseline: String,
    pub(crate) candidate: String,
    pub(crate) rows: Vec<Row>,
    pub(crate) warnings: Vec<String>,
}

/// One side: its label and its graded records.
pub(crate) struct Side {
    pub(crate) label: String,
    pub(crate) graded: Vec<(RunRecord, CaseGrade)>,
}

/// The label of a side: the one its records carry, else `fallback`.
fn label_of(records: &[RunRecord], fallback: &str) -> String {
    let labels: Vec<&str> = records.iter().filter_map(|r| r.label.as_deref()).collect();
    match labels.first() {
        Some(first) if labels.iter().all(|l| l == first) => (*first).to_owned(),
        _ => fallback.to_owned(),
    }
}

/// Puts two sides next to each other, case by case.
pub(crate) fn compare(baseline: &Side, candidate: &Side) -> Comparison {
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    for (side, is_baseline) in [(baseline, true), (candidate, false)] {
        for (_, grade) in &side.graded {
            let row = rows.entry(grade.case.clone()).or_insert_with(|| Row {
                case: grade.case.clone(),
                ..Row::default()
            });
            if is_baseline {
                row.baseline.add(grade);
            } else {
                row.candidate.add(grade);
            }
        }
    }
    let mut warnings = Vec::new();
    for row in rows.values() {
        if row.baseline.runs == 0 || row.candidate.runs == 0 {
            warnings.push(format!(
                "{}: only {} has runs of this case; it says nothing about the other",
                printable(&row.case),
                if row.baseline.runs == 0 {
                    "the candidate"
                } else {
                    "the baseline"
                }
            ));
        }
    }
    // The same case, fixture, brief and rubric on both sides, or the difference is not the harness.
    for (record, _) in &baseline.graded {
        let other = candidate.graded.iter().find(|(r, _)| r.case == record.case);
        let Some((other, _)) = other else { continue };
        let (a, b) = (&record.inputs, &other.inputs);
        for (what, same) in [
            ("case", a.case_blob == b.case_blob),
            ("fixture", a.fixture_tree == b.fixture_tree),
            ("brief version", a.brief_version == b.brief_version),
            ("rubric version", a.rubric_version == b.rubric_version),
        ] {
            let warning = format!(
                "{}: the sides ran with a different {what}; the comparison is not fair",
                printable(&record.case)
            );
            if !same && !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    Comparison {
        baseline: baseline.label.clone(),
        candidate: candidate.label.clone(),
        rows: rows.into_values().collect(),
        warnings,
    }
}

fn money(micro: Option<u64>) -> String {
    micro.map_or_else(
        || "no price".to_owned(),
        |m| format!("${}.{:04}", m / 1_000_000, m % 1_000_000 / 100),
    )
}

fn side_line(t: &Tally) -> String {
    if t.runs == 0 {
        return "no runs".to_owned();
    }
    format!(
        "{}/{} pass, {} tokens/run, {}/run",
        t.passed,
        t.runs,
        t.mean_tokens(),
        money(t.mean_usd())
    )
}

fn print(out: &mut dyn Write, comparison: &Comparison) {
    say(
        out,
        &printable(&format!(
            "baseline [{}] vs candidate [{}]",
            comparison.baseline, comparison.candidate
        )),
    );
    let (mut base, mut cand) = (Tally::default(), Tally::default());
    for row in &comparison.rows {
        say(out, &printable(&format!("{}:", row.case)));
        say(out, &format!("  baseline:  {}", side_line(&row.baseline)));
        say(out, &format!("  candidate: {}", side_line(&row.candidate)));
        for (total, tally) in [(&mut base, &row.baseline), (&mut cand, &row.candidate)] {
            total.runs += tally.runs;
            total.passed += tally.passed;
            total.tokens = total.tokens.saturating_add(tally.tokens);
            total.micro_usd = match (total.micro_usd, tally.micro_usd) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
            };
        }
    }
    say(out, "total:");
    say(out, &format!("  baseline:  {}", side_line(&base)));
    say(out, &format!("  candidate: {}", side_line(&cand)));
    for warning in &comparison.warnings {
        say(out, &format!("warning: {warning}"));
    }
}

fn read_side(path: &Path, fallback: &str) -> Result<(String, Vec<RunRecord>), String> {
    let records = if path.is_dir() {
        read_records(path)?
    } else {
        vec![read_record(path).map_err(|e| format!("{}: {e}", path.display()))?]
    };
    if records.is_empty() {
        return Err(format!("{}: no records", path.display()));
    }
    Ok((label_of(&records, fallback), records))
}

pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, args: &CompareArgs) -> ExitCode {
    let rules = match &args.factory {
        None => CostRules::default(),
        Some(path) => match crate::config::load(err, path, &crate::ProcessEnvironment) {
            Some(factory) => CostRules::from_factory(&factory),
            None => return ExitCode::from(2),
        },
    };
    let suite = FsSuite::new(&args.evals, YamlCaseParser);
    let mut sides = Vec::new();
    for (path, fallback) in [(&args.baseline, "baseline"), (&args.candidate, "candidate")] {
        let graded = read_side(path, fallback).and_then(|(label, records)| {
            records
                .into_iter()
                .map(|record| {
                    grade_record(&suite, &record, &rules)
                        .map(|grade| (record, grade))
                        .map_err(|e| format!("{}: {e}", path.display()))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(|graded| Side { label, graded })
        });
        match graded {
            Ok(side) => sides.push(side),
            Err(reason) => {
                say(err, &printable(&format!("error: {reason}")));
                return ExitCode::from(2);
            }
        }
    }
    let comparison = compare(&sides[0], &sides[1]);
    if args.json {
        match serde_json::to_string_pretty(&comparison) {
            Ok(text) => say(out, &text),
            Err(error) => {
                say(err, &format!("error: {error}"));
                return ExitCode::from(2);
            }
        }
    } else {
        print(out, &comparison);
    }
    ExitCode::SUCCESS
}
