//! The statistics against reference values computed with python3 (`math.comb`, exact).

use super::stats::*;

fn near(got: f64, want: f64, what: &str) {
    assert!((got - want).abs() < 5e-4, "{what}: got {got}, want {want}");
}

fn wilson_is(passed: u32, total: u32, low: f64, high: f64) {
    let got = wilson(passed, total).unwrap();
    near(got.low, low, &format!("{passed}/{total} low"));
    near(got.high, high, &format!("{passed}/{total} high"));
}

#[test]
fn wilson_matches_reference_values() {
    // z = 1.959963984540054; centre (p + z²/2n) / (1 + z²/n), half-width z·sqrt(p(1-p)/n + z²/4n²) / (1 + z²/n)
    wilson_is(0, 10, 0.0, 0.2775);
    wilson_is(5, 10, 0.2366, 0.7634);
    wilson_is(10, 10, 0.7225, 1.0);
    wilson_is(49, 54, 0.8009, 0.9598);
    wilson_is(51, 54, 0.8489, 0.9809);
}

#[test]
fn wilson_without_trials_is_none() {
    assert!(wilson(0, 0).is_none());
}

#[test]
fn fisher_matches_reference_p_values() {
    // scipy-free: sum of hypergeometric probabilities <= the observed one (math.comb)
    near(fisher_exact((3, 3), (0, 3)), 0.1, "[[3,0],[0,3]]");
    near(fisher_exact((0, 3), (3, 3)), 0.1, "[[0,3],[3,0]]");
    near(fisher_exact((8, 10), (1, 10)), 0.005_477, "[[8,2],[1,9]]");
    near(fisher_exact((3, 3), (1, 3)), 0.4, "[[3,0],[1,2]]");
    near(fisher_exact((2, 3), (1, 3)), 1.0, "[[2,1],[1,2]]");
    near(fisher_exact((5, 10), (5, 10)), 1.0, "equal");
    near(fisher_exact((10, 10), (2, 10)), 0.000_714, "[[10,0],[2,8]]");
    near(fisher_exact((0, 50), (5, 50)), 0.056_28, "[[0,50],[5,45]]");
}

#[test]
fn with_three_runs_per_side_a_case_can_never_be_significant() {
    for a in 0..=3 {
        for b in 0..=3 {
            assert!(fisher_exact((a, 3), (b, 3)) >= 0.1 - 1e-9, "{a} vs {b}");
        }
    }
}

fn third(n: i32) -> f64 {
    f64::from(n) / 3.0
}

#[test]
fn bootstrap_mean_is_deterministic() {
    let values: Vec<f64> = (0..12).map(|i| third(i % 3 - 1)).collect();
    assert_eq!(bootstrap_mean(&values), bootstrap_mean(&values));
}

#[test]
fn bootstrap_mean_tells_better_worse_and_tie() {
    let better: Vec<f64> = (0..20).map(|i| third(1 + i % 2)).collect();
    let worse: Vec<f64> = better.iter().map(|v| -v).collect();
    let tie: Vec<f64> = (0..20)
        .map(|i| third(if i % 2 == 0 { 1 } else { -1 }))
        .collect();
    assert_eq!(
        bootstrap_mean(&better).unwrap().direction(),
        Direction::Above
    );
    assert_eq!(
        bootstrap_mean(&worse).unwrap().direction(),
        Direction::Below
    );
    assert_eq!(bootstrap_mean(&tie).unwrap().direction(), Direction::Within);
    assert!(bootstrap_mean(&[]).is_none());
}

#[test]
fn a_constant_difference_has_a_degenerate_interval() {
    let got = bootstrap_mean(&[0.5; 7]).unwrap();
    near(got.low, 0.5, "low");
    near(got.high, 0.5, "high");
}

#[test]
fn bootstrap_median_change_tells_lower_higher_and_tie() {
    let case = |b: u64, c: u64| (vec![b, b, b], vec![c, c, c]);
    let lower: Vec<_> = (0..10).map(|_| case(100, 50)).collect();
    let higher: Vec<_> = (0..10).map(|_| case(100, 150)).collect();
    let same: Vec<_> = (0..10).map(|_| case(100, 100)).collect();
    let got = bootstrap_median_change(&lower).unwrap();
    assert_eq!(got.direction(), Direction::Below);
    near(got.low, -0.5, "low");
    assert_eq!(
        bootstrap_median_change(&higher).unwrap().direction(),
        Direction::Above
    );
    assert_eq!(
        bootstrap_median_change(&same).unwrap().direction(),
        Direction::Within
    );
    assert_eq!(
        bootstrap_median_change(&lower),
        bootstrap_median_change(&lower)
    );
}

#[test]
fn bootstrap_median_change_needs_values_on_both_sides() {
    assert!(bootstrap_median_change(&[(vec![], vec![1])]).is_none());
    assert!(bootstrap_median_change(&[(vec![1], vec![])]).is_none());
    assert!(bootstrap_median_change(&[(vec![0], vec![1])]).is_none());
}

#[test]
fn the_hierarchical_bootstrap_is_wider_than_the_case_only_one_when_runs_vary_within_cases() {
    // 10 identical cases: 2/3 on both sides. Case-only sees no difference at all (width 0); the
    // runs of a case could have come out differently, and the two-level bootstrap says so.
    let cases: Vec<CasePasses> = vec![((2, 3), (2, 3)); 10];
    let flat = bootstrap_mean(&[0.0; 10]).unwrap();
    let hier = bootstrap_pass_difference(&cases).unwrap();
    assert!(
        hier.high - hier.low > flat.high - flat.low + 0.2,
        "{hier:?} vs {flat:?}"
    );
    assert_eq!(hier.direction(), Direction::Within);
    assert_eq!(bootstrap_pass_difference(&cases), Some(hier));
}

#[test]
fn eighteen_cases_of_three_runs_with_a_clearly_better_candidate_are_better() {
    let better: Vec<CasePasses> = vec![((1, 3), (3, 3)); 18];
    assert_eq!(
        bootstrap_pass_difference(&better).unwrap().direction(),
        Direction::Above
    );
    let worse: Vec<CasePasses> = vec![((3, 3), (1, 3)); 18];
    assert_eq!(
        bootstrap_pass_difference(&worse).unwrap().direction(),
        Direction::Below
    );
    assert!(bootstrap_pass_difference(&[]).is_none());
}

#[test]
fn the_hierarchical_median_change_is_wider_than_without_resampling_runs() {
    // Runs differ within each case; with the same cases, resampling runs widens the interval.
    let case = || (vec![100, 100, 300], vec![100, 100, 300]);
    let cases: Vec<_> = (0..10).map(|_| case()).collect();
    let got = bootstrap_median_change(&cases).unwrap();
    assert!(got.high - got.low > 0.3, "{got:?}");
    assert_eq!(got.direction(), Direction::Within);
}
