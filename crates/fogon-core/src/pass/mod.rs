//! The pass (screen 7 of the desktop app): an issue's pull requests as GitHub sees them and what
//! each gate of the brigade said (FOGO-85 "The pass", FOGO-94). Pure rules over what the ports
//! return; no I/O.

pub mod application;
pub mod domain;
