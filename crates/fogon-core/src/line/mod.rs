//! The line (screen 4 of the desktop app): what each station is doing right now, as short action
//! lines built from a run's messages. Nothing of a tool's input or output is ever forwarded: a
//! line is a fixed template filled with allow-listed fields (FOGO-85 "The line", FOGO-92).

pub mod application;
pub mod domain;
