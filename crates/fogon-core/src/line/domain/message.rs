//! One run message as the orchestrator adapter keeps it: only the fields the port hands over.

use crate::factory::domain::Timestamp;

/// The most bytes the adapter keeps of any text field of a message.
pub const MAX_FIELD_BYTES: usize = 256;

/// A text field of a message as the adapter kept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The first [`MAX_FIELD_BYTES`] bytes of the text, cut on a character boundary.
    pub text: String,
    /// Whether the text was longer and was cut.
    pub cut: bool,
}

/// What is read of one message of a run: no content, no tool output, nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMessage {
    /// Sequence number inside the run.
    pub seq: u64,
    /// When the message was written, when the orchestrator says.
    pub at: Option<Timestamp>,
    /// `text`, `tool_use`, `tool_result`, `error`, ...
    pub kind: String,
    /// The tool's name.
    pub tool: Option<String>,
    /// The tool input's `file_path`, else `notebook_path`, else `path`.
    pub path: Option<Field>,
    /// The tool input's `command`.
    pub command: Option<Field>,
}
