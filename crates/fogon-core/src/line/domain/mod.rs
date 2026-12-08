//! The summarizer: one run message in, at most one action line out.

mod path;
mod summarizer;

#[cfg(test)]
mod path_tests;
#[cfg(test)]
mod summarizer_tests;

pub use path::{ShownPath, shown_path};
pub use summarizer::{Field, Line, MAX_FIELD_BYTES, RunMessage, summarize};
