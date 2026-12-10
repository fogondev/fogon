//! The deterministic CI gate of the `integration` step (D76): the decision, with no LLM.

mod criteria;
mod decide;
mod excerpt;
mod handoff;
mod header_writer;
mod reviews_only;
mod verdict;

#[cfg(test)]
mod criteria_tests;
#[cfg(test)]
mod decide_tests;
#[cfg(test)]
mod excerpt_tests;
#[cfg(test)]
mod handoff_tests;
#[cfg(test)]
mod header_writer_tests;
#[cfg(test)]
mod reviews_only_tests;
#[cfg(test)]
mod verdict_tests;

pub use criteria::{
    Covers, CriteriaReport, Criterion, EntryError, LogRead, MappingError, Proof, Row,
    check_mapping, parse_mapping,
};
pub use decide::{
    Case, CheckRun, Child, Decision, FailedCheck, Finding, Limits, Observation, Pull, Rejection,
    RequiredCheck, Review, clean_name, decide, no_handoff, no_mapping, rejection_of,
};
pub use excerpt::{Annotation, JobLog, clean_line, excerpt, fenced};
pub use handoff::{
    Handoff, HeaderRead, MAX_HEADER_BYTES, MAX_HEADER_LINES, RawCriterion, StrictHeader,
    newest_handoff, read_header, read_message_header,
};
pub use header_writer::{HANDOFF_ENTRY, HeaderFields, check_header, compose_message};
pub use reviews_only::{ChangedFile, Comparison, REVIEWS_PREFIX, reviews_only};
pub use verdict::{
    APPROVED_STATUS, APPROVED_TO, MAX_COMMENT_BYTES, Outcome, REJECT_LIMIT, RejectsMetadata,
    VerdictFacts, error_note, next_count, rejections_in, verdict_comment, yaml_quote,
};
