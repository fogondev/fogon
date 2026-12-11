//! Perspectives (harness v2, D99): the skills an agent loads while it works on a chat (security,
//! architecture, infra, frontend, backend, qa). The app shows each as a character that lights up
//! when its skill is loaded. This module reads a skill load out of a hook event and holds the port
//! where loads are kept and tied to chats.

pub mod application;
pub mod domain;
