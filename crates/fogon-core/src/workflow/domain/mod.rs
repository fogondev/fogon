//! Workflow domain.

pub mod ci_gate;
mod message_kind;
mod thread;
pub mod transitions;

pub use message_kind::{MessageKind, UnknownMessageKind};
pub use thread::{Author, AuthorKind, IssueRef, IssueThread, ThreadComment};
