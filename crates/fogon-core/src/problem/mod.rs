//! Problem reports (D103): what an agent in an unattended run tells a person when its task or its
//! environment is broken (a rotted credential, a missing file, a tool that fails in silence), and
//! the port where the reports are kept. The agent has one tool for it, `report_problem`; it always
//! gets the same acknowledgment, because nobody answers during the run.

pub mod application;
pub mod domain;
