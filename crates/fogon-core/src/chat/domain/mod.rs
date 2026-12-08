//! The chat's domain: cards and the thread.

mod card;
mod thread;

pub use card::{Card, CardOption, Raw};
pub use thread::{
    Answer, Author, ChatMessage, Context, RemoteMessage, RemoteRole, build, chips, split_header,
};
