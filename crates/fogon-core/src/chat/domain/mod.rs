//! The chat's domain: cards, the thread, its pages and the N3 guard.

mod card;
mod guard;
mod notes;
mod send;
mod thread;
mod window;

pub use card::{Card, CardOption, Raw};
pub use guard::{AgentRuntime, UNCHECKED, Verdict, judge, refusal};
pub use notes::{NoteBy, NoteInput, human_reply, issue_notes};
pub use send::{MAX_SEND_TEXT, message_content, random_submission_id, submission_id};
pub use thread::{
    Answer, Author, ChatMessage, Context, IssueNote, Key, RemoteMessage, RemoteRole, Source, build,
    chips, split_header,
};
pub use window::{Window, merge};
