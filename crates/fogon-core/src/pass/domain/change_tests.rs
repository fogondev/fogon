//! `AC35d` (core part): change detection.

use super::*;

fn facts(number: u64, ci: &'static str) -> PrFacts {
    PrFacts {
        repo: "o/r".into(),
        number,
        state: "open",
        head_sha: "a".repeat(40),
        ci,
        review_decision: None,
    }
}

#[test]
fn the_first_refresh_is_not_a_change() {
    let mut tracker = PassTracker::default();
    assert!(!tracker.knows("K-1"));
    assert!(!tracker.observe("K-1", vec![facts(1, "pending")]));
    assert!(tracker.knows("K-1"));
}

#[test]
fn a_changed_fact_is_a_change_once() {
    let mut tracker = PassTracker::default();
    tracker.observe("K-1", vec![facts(1, "pending")]);
    assert!(tracker.observe("K-1", vec![facts(1, "failing")]));
    assert!(!tracker.observe("K-1", vec![facts(1, "failing")]));
}

#[test]
fn the_order_of_the_pull_requests_does_not_matter() {
    let mut tracker = PassTracker::default();
    tracker.observe("K-1", vec![facts(1, "none"), facts(2, "none")]);
    assert!(!tracker.observe("K-1", vec![facts(2, "none"), facts(1, "none")]));
}

#[test]
fn a_pull_request_that_appears_or_goes_is_a_change() {
    let mut tracker = PassTracker::default();
    tracker.observe("K-1", vec![facts(1, "none")]);
    assert!(tracker.observe("K-1", vec![facts(1, "none"), facts(2, "none")]));
    assert!(tracker.observe("K-1", vec![]));
}

#[test]
fn an_issue_that_leaves_forgets_its_facts_and_starts_over() {
    let mut tracker = PassTracker::default();
    tracker.observe("K-1", vec![facts(1, "none")]);
    tracker.observe("K-2", vec![facts(1, "none")]);
    tracker.retain(["K-2"]);
    assert!(!tracker.knows("K-1"));
    assert!(tracker.knows("K-2"));
    assert!(!tracker.observe("K-1", vec![facts(1, "failing")]));
}
