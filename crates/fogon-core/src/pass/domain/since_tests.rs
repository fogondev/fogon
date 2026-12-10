//! The commit the gates approved, against the pull request's head.

use super::*;
use crate::factory::domain::Timestamp;

fn check(gate: &str, head: Option<&str>, at: i64) -> Check {
    Check {
        gate: gate.to_owned(),
        verdict: Verdict::Approved,
        pass: 1,
        head: head.map(str::to_owned),
        station: "qa".to_owned(),
        at: Timestamp(at),
    }
}

const HEAD: &str = "eecbefb0123456789abcdef0123456789abcdef0";

#[test]
fn the_newest_check_with_a_head_is_the_reference() {
    let checks = [
        check("ci", Some("44acd3e"), 10),
        check("qa", Some("1111111"), 30),
        check("late", None, 40),
    ];
    assert_eq!(checked_head(&checks, HEAD), Some("1111111"));
}

#[test]
fn no_head_in_any_check_means_no_reference() {
    assert_eq!(checked_head(&[check("qa", None, 1)], HEAD), None);
    assert_eq!(checked_head(&[], HEAD), None);
}

#[test]
fn a_pull_request_at_the_checked_commit_has_no_reference() {
    let whole = check("qa", Some(HEAD), 1);
    assert_eq!(checked_head(&[whole], HEAD), None);
    let short = check("qa", Some("eecbefb"), 1);
    assert_eq!(checked_head(&[short], HEAD), None);
    let other = check("qa", Some("eecbefc"), 1);
    assert_eq!(checked_head(&[other], HEAD), Some("eecbefc"));
}
