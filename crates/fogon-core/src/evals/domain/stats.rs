//! Statistics of the comparison of two sets of runs: a Wilson interval, Fisher's exact test and a
//! deterministic bootstrap over cases. Pure functions, no I/O.

/// A closed interval of a statistic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    /// The lower end.
    pub low: f64,
    /// The upper end.
    pub high: f64,
}

/// Where an interval of a difference lies relative to zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Entirely above zero.
    Above,
    /// Entirely below zero.
    Below,
    /// It contains zero.
    Within,
}

impl Interval {
    /// Whether the interval is entirely above, entirely below, or around zero.
    #[must_use]
    pub fn direction(&self) -> Direction {
        if self.low > 0.0 {
            Direction::Above
        } else if self.high < 0.0 {
            Direction::Below
        } else {
            Direction::Within
        }
    }
}

/// Resamples of the bootstrap.
pub const RESAMPLES: usize = 10_000;

/// The fixed seed of every bootstrap, so the same records always give the same interval.
pub const SEED: u64 = 0x464f_474f_4e5f_4556;

/// The normal quantile of a two-sided 95% interval.
const Z: f64 = 1.959_963_984_540_054;

/// The 95% Wilson score interval of `passed` successes in `total` trials; `None` without trials.
#[must_use]
pub fn wilson(passed: u32, total: u32) -> Option<Interval> {
    if total == 0 {
        return None;
    }
    let n = f64::from(total);
    let p = f64::from(passed.min(total)) / n;
    let z2 = Z * Z;
    let scale = 1.0 + z2 / n;
    let centre = (p + z2 / (2.0 * n)) / scale;
    let half = Z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / scale;
    Some(Interval {
        low: (centre - half).max(0.0),
        high: (centre + half).min(1.0),
    })
}

fn ln_factorial(n: u32) -> f64 {
    (2..=n).map(|k| f64::from(k).ln()).sum()
}

/// Two-sided p-value of Fisher's exact test on the 2x2 table of passes and fails per side; each
/// side is `(passed, total)`. It adds the probability of every table with the same margins that
/// is no more likely than the observed one.
#[must_use]
pub fn fisher_exact(baseline: (u32, u32), candidate: (u32, u32)) -> f64 {
    let (b_pass, b_total) = (baseline.0.min(baseline.1), baseline.1);
    let (c_pass, c_total) = (candidate.0.min(candidate.1), candidate.1);
    let (passes, total) = (b_pass + c_pass, b_total + c_total);
    if total == 0 {
        return 1.0;
    }
    // P(x passes on the baseline) = C(passes, x) C(total - passes, b_total - x) / C(total, b_total)
    let ln_choose = |n: u32, k: u32| ln_factorial(n) - ln_factorial(k) - ln_factorial(n - k);
    let prob = |x: u32| {
        (ln_choose(passes, x) + ln_choose(total - passes, b_total - x) - ln_choose(total, b_total))
            .exp()
    };
    let lowest = b_total.saturating_sub(total - passes);
    let highest = passes.min(b_total);
    let observed = prob(b_pass);
    let p: f64 = (lowest..=highest)
        .map(prob)
        .filter(|q| *q <= observed * (1.0 + 1e-9))
        .sum();
    p.min(1.0)
}

/// splitmix64: a tiny deterministic generator, enough for resampling.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// An index below `len` (the modulo bias is below 2^-50 for any realistic `len`).
    fn index(&mut self, len: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(len).unwrap_or(1)).unwrap_or(0)
    }
}

/// The 2.5th and 97.5th percentiles of the resampled statistics.
fn percentile_interval(mut stats: Vec<f64>) -> Option<Interval> {
    if stats.is_empty() {
        return None;
    }
    stats.sort_by(f64::total_cmp);
    let tail = stats.len() * 25 / 1000;
    Some(Interval {
        low: *stats.get(tail)?,
        high: *stats.get(stats.len() - 1 - tail)?,
    })
}

/// One case: `(passed, total)` of the baseline and of the candidate.
pub type CasePasses = ((u32, u32), (u32, u32));

/// Passes among `total` runs drawn with replacement from a case that has `passed` of them.
fn resampled_passes(rng: &mut SplitMix64, (passed, total): (u32, u32)) -> u32 {
    let draws = (0..total).filter(|_| rng.next() % u64::from(total) < u64::from(passed));
    u32::try_from(draws.count()).unwrap_or(u32::MAX)
}

/// 95% percentile bootstrap interval of the paired pass-rate difference (candidate minus
/// baseline), in two levels: cases are resampled with replacement, then the runs of each picked
/// case are resampled with replacement, independently per side. The statistic is the mean over
/// the picked cases of the candidate pass fraction minus the baseline one. Resampling runs
/// accounts for the noise within a case, which the case-only bootstrap ignores. `None` when there
/// is no case or a case has a side without runs.
#[must_use]
pub fn bootstrap_pass_difference(cases: &[CasePasses]) -> Option<Interval> {
    if cases.is_empty() || cases.iter().any(|(b, c)| b.1 == 0 || c.1 == 0) {
        return None;
    }
    let mut rng = SplitMix64(SEED);
    let n = f64::from(u32::try_from(cases.len()).unwrap_or(u32::MAX));
    let diffs = (0..RESAMPLES)
        .map(|_| {
            let sum: f64 = (0..cases.len())
                .map(|_| {
                    let (base, cand) = cases[rng.index(cases.len())];
                    let fraction = |rng: &mut SplitMix64, side: (u32, u32)| {
                        f64::from(resampled_passes(rng, side)) / f64::from(side.1)
                    };
                    let (b, c) = (fraction(&mut rng, base), fraction(&mut rng, cand));
                    c - b
                })
                .sum();
            sum / n
        })
        .collect();
    percentile_interval(diffs)
}

/// Case-only bootstrap of the mean of `values` (one per case): the reference the hierarchical
/// bootstrap is compared with in tests. It ignores the noise within a case.
#[cfg(test)]
pub(super) fn bootstrap_mean(values: &[f64]) -> Option<Interval> {
    if values.is_empty() {
        return None;
    }
    let mut rng = SplitMix64(SEED);
    let n = f64::from(u32::try_from(values.len()).unwrap_or(u32::MAX));
    let means = (0..RESAMPLES)
        .map(|_| {
            let sum: f64 = (0..values.len())
                .map(|_| values[rng.index(values.len())])
                .sum();
            sum / n
        })
        .collect();
    percentile_interval(means)
}

/// Median of values already sorted.
#[allow(clippy::cast_precision_loss)] // counts and token totals are far below 2^53
fn sorted_median(values: &[u64]) -> Option<f64> {
    let n = values.len();
    let low = *values.get(n.checked_sub(1)? / 2)?;
    let high = *values.get(n / 2)?;
    Some((low as f64).midpoint(high as f64))
}

/// 95% percentile bootstrap interval of the relative change of the pooled median: each case holds
/// the values of its baseline and candidate runs; cases are resampled with replacement, then the
/// runs of each picked case with replacement per side, and the medians are taken over the pooled
/// resampled runs. `None` when a side has no value.
#[must_use]
pub fn bootstrap_median_change(cases: &[(Vec<u64>, Vec<u64>)]) -> Option<Interval> {
    if cases.is_empty() {
        return None;
    }
    let mut rng = SplitMix64(SEED);
    let mut changes = Vec::new();
    for _ in 0..RESAMPLES {
        let (mut base, mut cand) = (Vec::new(), Vec::new());
        for _ in 0..cases.len() {
            let (b, c) = &cases[rng.index(cases.len())];
            for (values, pool) in [(b, &mut base), (c, &mut cand)] {
                pool.extend((0..values.len()).map(|_| values[rng.index(values.len())]));
            }
        }
        base.sort_unstable();
        cand.sort_unstable();
        if let (Some(b), Some(c)) = (sorted_median(&base), sorted_median(&cand))
            && b > 0.0
        {
            changes.push((c - b) / b);
        }
    }
    percentile_interval(changes)
}
