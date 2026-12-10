//! Comparing a baseline and a candidate set of graded records (decision 7).

use std::collections::{BTreeMap, BTreeSet};

use super::stats::{self, Direction, Interval};
use super::{CaseGrade, Judgment, Rubric, RunRecord, Verdict, printable};

/// A record and its grade.
#[derive(Debug, Clone)]
pub struct Graded {
    /// The record.
    pub record: RunRecord,
    /// Its grade.
    pub grade: CaseGrade,
}

/// What one side did on one case: medians over its records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// Records that passed.
    pub passed: u32,
    /// Records.
    pub total: u32,
    /// Median tokens (all four kinds), when any record has usage.
    pub tokens: Option<u64>,
    /// Median cost in micro-USD, when any record has a price.
    pub cost: Option<u64>,
    /// Median agent turns, over the records that report them.
    pub turns: Option<u64>,
    /// Median wall time.
    pub duration_ms: u64,
}

/// The share of records of each side that met a criterion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionRate {
    /// The criterion id.
    pub criterion: String,
    /// Baseline records without a failure of it, and baseline records.
    pub baseline: (u32, u32),
    /// The same for the candidate.
    pub candidate: (u32, u32),
}

/// Model judgments of one `judge` criterion on one side: `(pass, fail, ungraded)`. `None` when
/// the side has no judgments at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeRate {
    /// The criterion id.
    pub criterion: String,
    /// The baseline's counts.
    pub baseline: Option<(u32, u32, u32)>,
    /// The candidate's counts.
    pub candidate: Option<(u32, u32, u32)>,
}

/// One case on both sides.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseComparison {
    /// The case id.
    pub case: String,
    /// The baseline.
    pub baseline: Side,
    /// The candidate.
    pub candidate: Side,
    /// Criteria that failed on either side.
    pub rubric: Vec<CriterionRate>,
    /// Two-sided Fisher exact p-value of the two pass rates of this case.
    pub p_value: f64,
}

impl CaseComparison {
    /// Compares pass rates without division: `-1` dropped, `1` rose, `0` equal.
    #[must_use]
    pub fn trend(&self) -> i8 {
        let base = u64::from(self.baseline.passed) * u64::from(self.candidate.total);
        let cand = u64::from(self.candidate.passed) * u64::from(self.baseline.total);
        match cand.cmp(&base) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }

    /// The pass rates differ and a two-sided Fisher exact test says it is not chance (p < 0.05).
    /// With the usual three runs per side this never holds: the smallest p-value is 0.1.
    #[must_use]
    pub fn significant(&self) -> bool {
        self.trend() != 0 && self.p_value < SIGNIFICANCE
    }
}

/// The p-value below which a per-case difference is called significant.
pub const SIGNIFICANCE: f64 = 0.05;

/// The pass rate of one side over all the compared runs, with its 95% Wilson interval.
#[derive(Debug, Clone, PartialEq)]
pub struct SideRate {
    /// Runs that passed.
    pub passed: u32,
    /// Runs.
    pub total: u32,
    /// The Wilson score interval of the rate.
    pub interval: Interval,
}

/// How much data a comparison has: the verdicts need at least [`MIN_CASES`] cases and
/// [`MIN_RUNS`] runs per side in every case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Samples {
    /// Cases on both sides.
    pub cases: usize,
    /// The fewest runs on one side of any case.
    pub runs: u32,
}

/// Fewest cases a verdict other than a tie needs.
pub const MIN_CASES: usize = 2;

/// Fewest runs per side, in every case, a verdict other than a tie needs.
pub const MIN_RUNS: u32 = 2;

impl Samples {
    /// Whether there is too little data to conclude anything.
    #[must_use]
    pub fn too_few(&self) -> bool {
        self.cases < MIN_CASES || self.runs < MIN_RUNS
    }
}

/// The aggregate pass rate of both sides and their paired difference.
#[derive(Debug, Clone, PartialEq)]
pub struct PassSummary {
    /// The baseline over all its runs.
    pub baseline: SideRate,
    /// The candidate over all its runs.
    pub candidate: SideRate,
    /// Cases the difference is paired over.
    pub cases: usize,
    /// Two-level bootstrap interval of candidate minus baseline pass rate, paired by case; `None`
    /// when the data is too thin ([`Samples::too_few`]).
    pub difference: Option<Interval>,
    /// The data the verdict rests on.
    pub samples: Samples,
}

impl PassSummary {
    /// Where the difference interval lies: `Above` is better, `Below` is worse. Always `Within`
    /// when the data is too thin.
    #[must_use]
    pub fn verdict(&self) -> Direction {
        self.difference.map_or(Direction::Within, |i| i.direction())
    }
}

/// Tokens, cost or time over all the runs of each side, and the bootstrap interval of the
/// relative change of the pooled median.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricSummary {
    /// `tokens`, `cost (micro-USD)` or `time (ms)`.
    pub name: &'static str,
    /// Baseline median over all its runs that have the metric.
    pub baseline: Option<u64>,
    /// Candidate median over all its runs that have the metric.
    pub candidate: Option<u64>,
    /// Interval of `(candidate - baseline) / baseline`; `None` when it cannot be estimated or the
    /// data is too thin.
    pub change: Option<Interval>,
}

/// The result of comparing two sets of records.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// Cases present on both sides, sorted.
    pub cases: Vec<CaseComparison>,
    /// Brigade inputs that differ: `roles/<id>` and `workflow`.
    pub under_test: Vec<String>,
    /// The aggregate pass rate of each side and their paired difference.
    pub pass: PassSummary,
    /// Tokens, cost and time over all runs.
    pub metrics: Vec<MetricSummary>,
    /// 1 when the aggregate pass rate is worse, else 0. Never counts single cases: with a few
    /// runs per side a case cannot tell a change from noise.
    pub regressions: usize,
    /// 1 when the aggregate pass rate is better, else 0.
    pub improvements: usize,
    /// Some case has one record on each side.
    pub single_sample: bool,
    /// Cases present on one side only.
    pub unpaired: Vec<String>,
    /// Model-judged criteria, in signals only: never in `regressions` (F7). Empty when neither
    /// side is judged.
    pub judged: Vec<JudgeRate>,
}

/// Percent change from `base` to `now`, rounded toward zero; `None` when `base` is 0.
#[must_use]
pub fn percent_delta(base: u64, now: u64) -> Option<i64> {
    if base == 0 {
        return None;
    }
    let delta = (i128::from(now) - i128::from(base)) * 100 / i128::from(base);
    i64::try_from(delta).ok()
}

fn median(mut values: Vec<u64>) -> Option<u64> {
    values.sort_unstable();
    let n = values.len();
    let low = *values.get(n.checked_sub(1)? / 2)?;
    let high = *values.get(n / 2)?;
    Some(low.midpoint(high))
}

fn token_total(g: &Graded) -> Option<u64> {
    g.grade.tokens.map(|t| {
        t.input
            .saturating_add(t.output)
            .saturating_add(t.cache_read)
            .saturating_add(t.cache_write)
    })
}

fn side(records: &[&Graded]) -> Side {
    let tokens = records.iter().filter_map(|g| token_total(g)).collect();
    Side {
        passed: u32::try_from(records.iter().filter(|g| g.grade.passed).count())
            .unwrap_or(u32::MAX),
        total: u32::try_from(records.len()).unwrap_or(u32::MAX),
        tokens: median(tokens),
        cost: median(
            records
                .iter()
                .filter_map(|g| g.grade.cost.as_ref()?.micro_usd)
                .collect(),
        ),
        turns: median(
            records
                .iter()
                .filter_map(|g| {
                    g.record
                        .turns
                        .iter()
                        .map(|t| t.num_turns)
                        .sum::<Option<u32>>()
                        .map(u64::from)
                })
                .collect(),
        ),
        duration_ms: median(records.iter().map(|g| g.grade.duration_ms).collect()).unwrap_or(0),
    }
}

fn by_case(records: &[Graded]) -> BTreeMap<&str, Vec<&Graded>> {
    let mut map: BTreeMap<&str, Vec<&Graded>> = BTreeMap::new();
    for graded in records {
        map.entry(graded.record.case.as_str())
            .or_default()
            .push(graded);
    }
    map
}

fn pick<'a>(map: &BTreeMap<&str, Vec<&'a Graded>>, cases: &[&str]) -> Vec<&'a RunRecord> {
    cases
        .iter()
        .flat_map(|c| map.get(c).into_iter().flatten())
        .map(|g| &g.record)
        .collect()
}

/// Compares two sets of graded records, case by case.
///
/// # Errors
/// A one-line reason naming the field when the sides differ in a suite input that is not under
/// test, or when they share no case.
pub fn compare(
    baseline: &[Graded],
    candidate: &[Graded],
    rubric: &Rubric,
) -> Result<Comparison, String> {
    let (base, cand) = (by_case(baseline), by_case(candidate));
    let paired: Vec<&str> = base
        .keys()
        .filter(|c| cand.contains_key(*c))
        .copied()
        .collect();
    if paired.is_empty() {
        return Err("the sides have no case in common".to_owned());
    }
    let unpaired = base
        .keys()
        .chain(cand.keys())
        .filter(|c| !paired.contains(c))
        .map(|c| printable(c))
        .collect();
    let (base_records, cand_records) = (pick(&base, &paired), pick(&cand, &paired));
    refuse_incomparable(&base_records, &cand_records)?;
    refuse_mixed_judges(&base_records, &cand_records)?;
    let cases: Vec<CaseComparison> = paired
        .iter()
        .map(|case| {
            let (b, c) = (&base[case], &cand[case]);
            let (side_b, side_c) = (side(b), side(c));
            CaseComparison {
                case: printable(case),
                baseline: side_b.clone(),
                candidate: side_c.clone(),
                rubric: rates(rubric, b, c),
                p_value: stats::fisher_exact(
                    (side_b.passed, side_b.total),
                    (side_c.passed, side_c.total),
                ),
            }
        })
        .collect();
    let pass = pass_summary(&cases);
    let metrics = metrics(&paired, &base, &cand, pass.samples.too_few());
    Ok(Comparison {
        regressions: usize::from(pass.verdict() == Direction::Below),
        improvements: usize::from(pass.verdict() == Direction::Above),
        pass,
        metrics,
        single_sample: cases
            .iter()
            .any(|c| c.baseline.total == 1 && c.candidate.total == 1),
        under_test: under_test(&base_records, &cand_records),
        unpaired,
        judged: judge_rates(&base_records, &cand_records),
        cases,
    })
}

/// Pass rates over all runs with Wilson intervals, and the two-level bootstrap of the paired
/// difference.
fn pass_summary(cases: &[CaseComparison]) -> PassSummary {
    let total = |pick: fn(&CaseComparison) -> &Side| -> SideRate {
        let passed = cases.iter().map(|c| pick(c).passed).sum();
        let total = cases.iter().map(|c| pick(c).total).sum();
        SideRate {
            passed,
            total,
            interval: stats::wilson(passed, total).unwrap_or(Interval {
                low: 0.0,
                high: 1.0,
            }),
        }
    };
    let samples = Samples {
        cases: cases.len(),
        runs: cases
            .iter()
            .map(|c| c.baseline.total.min(c.candidate.total))
            .min()
            .unwrap_or(0),
    };
    let counts: Vec<stats::CasePasses> = cases
        .iter()
        .map(|c| {
            (
                (c.baseline.passed, c.baseline.total),
                (c.candidate.passed, c.candidate.total),
            )
        })
        .collect();
    PassSummary {
        baseline: total(|c| &c.baseline),
        candidate: total(|c| &c.candidate),
        cases: cases.len(),
        difference: if samples.too_few() {
            None
        } else {
            stats::bootstrap_pass_difference(&counts)
        },
        samples,
    }
}

type Pick = fn(&Graded) -> Option<u64>;

/// The values of a metric on the baseline and candidate runs of one case.
type CaseValues = (Vec<u64>, Vec<u64>);

/// Tokens, cost and time: the median over all runs of each side and the bootstrap of the relative
/// change of that pooled median, resampling cases and then the runs of each.
fn metrics(
    paired: &[&str],
    base: &BTreeMap<&str, Vec<&Graded>>,
    cand: &BTreeMap<&str, Vec<&Graded>>,
    too_few: bool,
) -> Vec<MetricSummary> {
    let list: [(&'static str, Pick); 3] = [
        ("tokens", token_total),
        ("cost (micro-USD)", |g| g.grade.cost.as_ref()?.micro_usd),
        ("time (ms)", |g| Some(g.grade.duration_ms)),
    ];
    list.into_iter()
        .map(|(name, pick)| {
            let per_case: Vec<CaseValues> = paired
                .iter()
                .map(|case| {
                    let values = |map: &BTreeMap<&str, Vec<&Graded>>| -> Vec<u64> {
                        map[case].iter().filter_map(|g| pick(g)).collect()
                    };
                    (values(base), values(cand))
                })
                .collect();
            let pooled = |side: fn(&CaseValues) -> &Vec<u64>| {
                median(
                    per_case
                        .iter()
                        .flat_map(|c| side(c).iter().copied())
                        .collect(),
                )
            };
            MetricSummary {
                name,
                baseline: pooled(|c| &c.0),
                candidate: pooled(|c| &c.1),
                change: if too_few {
                    None
                } else {
                    stats::bootstrap_median_change(&per_case)
                },
            }
        })
        .collect()
}

fn counts(records: &[&RunRecord], id: &str) -> (u32, u32, u32) {
    let count = |verdict: Verdict| {
        let n = records
            .iter()
            .flat_map(|r| &r.judgments)
            .filter(|j| j.criterion == id && j.verdict == verdict)
            .count();
        u32::try_from(n).unwrap_or(u32::MAX)
    };
    (
        count(Verdict::Pass),
        count(Verdict::Fail),
        count(Verdict::Ungraded),
    )
}

fn judge_rates(base: &[&RunRecord], cand: &[&RunRecord]) -> Vec<JudgeRate> {
    let judged = |records: &[&RunRecord]| records.iter().any(|r| !r.judgments.is_empty());
    let (base_judged, cand_judged) = (judged(base), judged(cand));
    let ids: BTreeSet<&str> = base
        .iter()
        .chain(cand)
        .flat_map(|r| &r.judgments)
        .map(|j| j.criterion.as_str())
        .collect();
    ids.into_iter()
        .map(|id| JudgeRate {
            criterion: printable(id),
            baseline: base_judged.then(|| counts(base, id)),
            candidate: cand_judged.then(|| counts(cand, id)),
        })
        .collect()
}

/// When both sides are judged they must have been judged the same way: one grader model, rubric
/// version and prompt version across all their judgments.
fn refuse_mixed_judges(base: &[&RunRecord], cand: &[&RunRecord]) -> Result<(), String> {
    type Field = (&'static str, fn(&Judgment) -> String);
    let judgments = || base.iter().chain(cand).flat_map(|r| &r.judgments);
    if !base.iter().any(|r| !r.judgments.is_empty())
        || !cand.iter().any(|r| !r.judgments.is_empty())
    {
        return Ok(());
    }
    let fields: [Field; 3] = [
        ("grader.model", |j| j.grader.model.clone()),
        ("rubric_version", |j| j.rubric_version.to_string()),
        ("grader_prompt_version", |j| {
            j.grader_prompt_version.to_string()
        }),
    ];
    for (name, value) in fields {
        let set: BTreeSet<String> = judgments().map(value).collect();
        if set.len() > 1 {
            return Err(format!(
                "the judgments differ in {name}: {}",
                printable(&set.into_iter().collect::<Vec<_>>().join("; "))
            ));
        }
    }
    Ok(())
}

fn rates(rubric: &Rubric, base: &[&Graded], cand: &[&Graded]) -> Vec<CriterionRate> {
    let rate = |records: &[&Graded], id: &str| {
        let met = records
            .iter()
            .filter(|g| g.grade.rubric.iter().all(|f| f.criterion != id))
            .count();
        (
            u32::try_from(met).unwrap_or(u32::MAX),
            u32::try_from(records.len()).unwrap_or(u32::MAX),
        )
    };
    rubric
        .criteria
        .iter()
        .map(|c| CriterionRate {
            criterion: c.id.clone(),
            baseline: rate(base, &c.id),
            candidate: rate(cand, &c.id),
        })
        .filter(|r| r.baseline.0 != r.baseline.1 || r.candidate.0 != r.candidate.1)
        .collect()
}

fn refuse_incomparable(base: &[&RunRecord], cand: &[&RunRecord]) -> Result<(), String> {
    type Field = (&'static str, fn(&RunRecord) -> String);
    // `model` is not here: the model of a role is in its `ROLE.md`, a brigade input under test.
    let fields: [Field; 7] = [
        ("case_blob", |r| {
            format!("{}: {}", r.case, r.inputs.case_blob)
        }),
        ("fixture_tree", |r| {
            format!("{}: {}", r.case, r.inputs.fixture_tree)
        }),
        ("brief_version", |r| r.inputs.brief_version.to_string()),
        ("rubric_version", |r| r.inputs.rubric_version.to_string()),
        ("runner", |r| r.inputs.runner.clone()),
        ("provider", |r| format!("{:?}", r.inputs.provider)),
        ("image", |r| format!("{:?}", r.inputs.image)),
    ];
    for (name, value) in fields {
        let set = |records: &[&RunRecord]| -> BTreeSet<String> {
            records.iter().map(|r| value(r)).collect()
        };
        let (b, c) = (set(base), set(cand));
        if b != c {
            let shown =
                |s: &BTreeSet<String>| printable(&s.iter().cloned().collect::<Vec<_>>().join("; "));
            return Err(format!(
                "the sides differ in {name} (baseline {}, candidate {})",
                shown(&b),
                shown(&c)
            ));
        }
    }
    Ok(())
}

fn under_test(base: &[&RunRecord], cand: &[&RunRecord]) -> Vec<String> {
    let blobs = |records: &[&RunRecord], role: &str| -> BTreeSet<String> {
        records
            .iter()
            .map(|r| r.inputs.roles.get(role).cloned().unwrap_or_default())
            .collect()
    };
    let roles: BTreeSet<&String> = base
        .iter()
        .chain(cand)
        .flat_map(|r| r.inputs.roles.keys())
        .collect();
    let mut out: Vec<String> = roles
        .into_iter()
        .filter(|role| blobs(base, role) != blobs(cand, role))
        .map(|role| format!("roles/{}", printable(role)))
        .collect();
    let workflow = |records: &[&RunRecord]| -> BTreeSet<String> {
        records.iter().map(|r| r.inputs.workflow.clone()).collect()
    };
    if workflow(base) != workflow(cand) {
        out.push("workflow".to_owned());
    }
    out
}
