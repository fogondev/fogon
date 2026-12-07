//! QA runner adapter (D53): the filesystem, git, cargo build, processes and evidence the
//! `fogon-core` QA use cases run against. Unix only: it relies on process groups and `/bin/kill`.

mod build;
mod evidence;
mod fs;
mod process;
mod source;
mod sweep;
mod workspace;

pub use build::CargoBuilder;
pub use evidence::StdEvidenceStore;
pub use fs::StdFilesystem;
pub use process::StdProcessRunner;
pub use source::StdSource;
pub use workspace::StdWorkspace;
