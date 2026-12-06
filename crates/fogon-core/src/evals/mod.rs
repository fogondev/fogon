//! Brigade evals (D48): cases graded by the effects a role's turn produces.
//!
//! A case fixes the world before one role's turn and the effects that must hold after it. A run
//! record holds the effects the harness observed; grading compares the two. No I/O here: the
//! suite is read through the [`application::SuiteSource`] port.

pub mod application;
pub mod domain;
