//! The chat with the project's agent (D57): cards, authors, answers and the thread. A chat is the
//! thread of a ticket (D116); [`control`] is the port to the orchestrator that holds it.

pub mod application;
pub mod control;
pub mod domain;
