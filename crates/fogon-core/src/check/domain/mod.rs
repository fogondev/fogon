//! The check's domain: required checks on a pull request head, the criteria mapped to tests, and
//! the table that shows them. No I/O.

mod criteria;
mod decide;
mod excerpt;
mod reviews_only;

#[cfg(test)]
mod criteria_tests;
#[cfg(test)]
mod decide_tests;
#[cfg(test)]
mod excerpt_tests;
#[cfg(test)]
mod reviews_only_tests;

pub use criteria::{
    Covers, CriteriaReport, Criterion, EntryError, LogRead, MappingError, Proof, RawCriterion, Row,
    check_mapping, parse_mapping,
};
pub use decide::{
    Case, CheckRun, Decision, FailedCheck, Finding, Limits, Observation, Pull, Rejection,
    RequiredCheck, Review, clean_name, decide, no_mapping, rejection_of,
};
pub use excerpt::{Annotation, JobLog, clean_line, excerpt, fenced};
pub use reviews_only::{ChangedFile, Comparison, REVIEWS_PREFIX, reviews_only};
