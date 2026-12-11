//! The check's domain: required checks on a pull request head, the criteria mapped to tests, and
//! the table that shows them. No I/O.

mod body;
mod criteria;
mod decide;
mod excerpt;
mod reviews_only;
mod verdict;

#[cfg(test)]
mod criteria_tests;
#[cfg(test)]
mod decide_tests;
#[cfg(test)]
mod excerpt_tests;
#[cfg(test)]
mod reviews_only_tests;
#[cfg(test)]
mod verdict_tests;

pub use body::{BlockError, Entry, criteria_block};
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
pub use verdict::{
    CheckLine, CheckState, CriterionLine, Evidence, EvidenceKind, Judging, Mergeability, Outcome,
    Problem, Standing, Verdict, judge, log_jobs, needs_logs,
};
