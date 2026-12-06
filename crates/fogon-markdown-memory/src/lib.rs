//! Markdown memory adapter: role and project memory as markdown files in git.
//!
//! Driven adapter of the memory context (D10). Role memory is
//! `roles/<role>/MEMORY.md` in the memory repo (ADR 0009); recall searches it with an
//! in-memory SQLite FTS5 index rebuilt when the file changes (ADR 0008).

mod git;
mod index;
mod memory;
mod project;
mod proposals;

pub use memory::MarkdownMemory;
