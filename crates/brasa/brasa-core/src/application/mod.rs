//! Use cases and ports.
//!
//! [`Brasa`] is the entry point: build it with a [`MemoryStore`](ports::MemoryStore), an
//! [`EvidenceProvider`](ports::EvidenceProvider) and a [`Clock`](ports::Clock), then call its
//! use cases. [`InMemoryStore`] is a complete store in memory, for tests and examples.

mod in_memory;
mod portable;
pub mod ports;
mod requests;
mod service;

pub use in_memory::InMemoryStore;
pub use portable::{Exported, Imported};
pub use requests::{
    BrasaError, CloseReport, CloseTask, Consolidate, Consolidated, Lesson, LessonFate, LessonLink,
    Note, Propose, Recall, SweepReport,
};
pub use service::Brasa;
