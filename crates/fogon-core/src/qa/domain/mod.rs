//! The scenario model (schema version 1), placeholders, the validator and step results.

mod placeholder;
mod provenance;
mod result;
mod scenario;
mod validate;
#[cfg(test)]
mod validate_tests;

pub use placeholder::{Placeholder, PlaceholderError, PlaceholderValues, placeholders_in, render};
pub use provenance::{
    BASE_BRANCH, buildable_under_fogon, is_canonical_url, is_evidence_name, is_issue_branch,
};
pub use result::{
    EVIDENCE_CAP, ExitKind, Normalizer, ScenarioSummary, StepOutcome, StepRecord, StepStatus,
    check_expectation, classify, evidence_text, slug, unified_diff,
};
pub use scenario::{
    Emulators, Expectation, FileCopy, Input, MulticaEmulator, ProviderEmulator, RepoFixture,
    Scenario, Step, WaitLine,
};
pub use validate::{Refusal, ValidatedScenario, validate};
