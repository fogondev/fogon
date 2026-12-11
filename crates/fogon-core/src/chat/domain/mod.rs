//! The chat's domain: cards, the thread and its pages.

mod card;
mod send;
mod thread;
mod window;

pub use card::{Card, CardOption, Raw};
pub use send::{MAX_SEND_TEXT, message_content, random_submission_id, submission_id};
pub use thread::{
    Answer, Author, ChatMessage, Context, Key, RemoteMessage, RemoteRole, Source, build, chips,
    split_header,
};
pub use window::{Window, merge};
