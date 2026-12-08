//! Comparing a baseline and a candidate set of graded records (decision 7).

use std::collections::{BTreeMap, BTreeSet};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseComparison {
    /// The case id.
    pub case: String,
    /// The baseline.
    pub baseline: Side,
    /// The candidate.
    pub candidate: Side,
    /// Criteria that failed on either side.
    pub rubric: Vec<CriterionRate>,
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
}

/// The result of comparing two sets of records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// Cases present on both sides, sorted.
    pub cases: Vec<CaseComparison>,
    /// Brigade inputs that differ: `roles/<id>` and `workflow`.
    pub under_test: Vec<String>,
    /// Cases whose pass rate dropped.
    pub regressions: usize,
    /// Cases whose pass rate rose.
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

fn side(records: &[&Graded]) -> Side {
    let tokens = records
        .iter()
        .filter_map(|g| g.grade.tokens)
        .map(|t| {
            t.input
                .saturating_add(t.output)
                .saturating_add(t.cache_read)
                .saturating_add(t.cache_write)
        })
        .collect();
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
            CaseComparison {
                case: printable(case),
                baseline: side(b),
                candidate: side(c),
                rubric: rates(rubric, b, c),
            }
        })
        .collect();
    Ok(Comparison {
        regressions: cases.iter().filter(|c| c.trend() < 0).count(),
        improvements: cases.iter().filter(|c| c.trend() > 0).count(),
        single_sample: cases
            .iter()
            .any(|c| c.baseline.total == 1 && c.candidate.total == 1),
        under_test: under_test(&base_records, &cand_records),
        unpaired,
        judged: judge_rates(&base_records, &cand_records),
        cases,
    })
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
    let fields: [Field; 8] = [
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
        ("model", |r| format!("{:?}", r.inputs.model)),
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
