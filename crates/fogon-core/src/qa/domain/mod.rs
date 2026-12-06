//! The scenario model (schema version 1), placeholders and the validator.

mod placeholder;
mod scenario;
mod validate;
#[cfg(test)]
mod validate_tests;

pub use placeholder::{Placeholder, PlaceholderError, PlaceholderValues, placeholders_in, render};
pub use scenario::{
    Emulators, Expectation, FileCopy, Input, MulticaEmulator, ProviderEmulator, RepoFixture,
    Scenario, Step, WaitLine,
};
pub use validate::{Refusal, ValidatedScenario, validate};
