//! `AC35b`: the review decision.

use super::*;
use crate::workflow::domain::ci_gate::Review;

fn review(id: u64, user: Option<u64>, state: &str) -> Review {
    Review {
        id,
        user_id: user,
        state: state.into(),
    }
}

#[test]
fn no_reviews_and_plain_comments_decide_nothing() {
    assert_eq!(review_decision(&[]), None);
    assert_eq!(review_decision(&[review(1, Some(1), "COMMENTED")]), None);
    assert_eq!(review_decision(&[review(1, Some(1), "PENDING")]), None);
}

#[test]
fn an_approval_approves() {
    let decision = review_decision(&[review(1, Some(1), "APPROVED")]);
    assert_eq!(decision, Some(ReviewDecision::Approved));
}

#[test]
fn a_request_for_changes_wins_over_an_approval() {
    let reviews = [
        review(1, Some(1), "APPROVED"),
        review(2, Some(2), "CHANGES_REQUESTED"),
    ];
    assert_eq!(
        review_decision(&reviews),
        Some(ReviewDecision::ChangesRequested)
    );
}

#[test]
fn a_reviewer_s_later_review_replaces_the_earlier_one() {
    let reviews = [
        review(1, Some(1), "CHANGES_REQUESTED"),
        review(2, Some(1), "APPROVED"),
    ];
    assert_eq!(review_decision(&reviews), Some(ReviewDecision::Approved));
    let reversed = [reviews[1].clone(), reviews[0].clone()];
    assert_eq!(review_decision(&reversed), Some(ReviewDecision::Approved));
}

#[test]
fn a_dismissed_review_clears_the_reviewer() {
    let reviews = [
        review(1, Some(1), "APPROVED"),
        review(2, Some(1), "DISMISSED"),
    ];
    assert_eq!(review_decision(&reviews), None);
}

#[test]
fn a_comment_does_not_clear_an_earlier_decision() {
    let reviews = [
        review(1, Some(1), "APPROVED"),
        review(2, Some(1), "COMMENTED"),
    ];
    assert_eq!(review_decision(&reviews), Some(ReviewDecision::Approved));
}

#[test]
fn a_review_of_a_deleted_user_is_skipped() {
    assert_eq!(review_decision(&[review(1, None, "APPROVED")]), None);
}

#[test]
fn values_are_the_contract_words() {
    assert_eq!(ReviewDecision::Approved.as_str(), "approved");
    assert_eq!(
        ReviewDecision::ChangesRequested.as_str(),
        "changes_requested"
    );
}
