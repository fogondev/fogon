//! The review decision of a pull request, computed from its REST reviews (FOGO-94 Decision 7).

use std::collections::BTreeMap;

use crate::workflow::domain::ci_gate::Review;

/// What the reviews say, as far as REST can tell. `review_required` is never produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewDecision {
    /// Someone's last review approves and nobody's asks for changes.
    Approved,
    /// Someone's last review asks for changes.
    ChangesRequested,
}

impl ReviewDecision {
    /// The value the contract uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::ChangesRequested => "changes_requested",
        }
    }
}

/// The decision: per reviewer the review with the greatest id counts; a dismissed one clears the
/// reviewer; reviews of deleted users and plain comments are skipped.
#[must_use]
pub fn review_decision(reviews: &[Review]) -> Option<ReviewDecision> {
    let mut last: BTreeMap<u64, &Review> = BTreeMap::new();
    for review in reviews {
        let counts = matches!(
            review.state.as_str(),
            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
        );
        let Some(user) = review.user_id.filter(|_| counts) else {
            continue;
        };
        let slot = last.entry(user).or_insert(review);
        if review.id > slot.id {
            *slot = review;
        }
    }
    let has = |state: &str| last.values().any(|review| review.state == state);
    if has("CHANGES_REQUESTED") {
        Some(ReviewDecision::ChangesRequested)
    } else if has("APPROVED") {
        Some(ReviewDecision::Approved)
    } else {
        None
    }
}
