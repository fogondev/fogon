//! QA runner adapter. In part A1 of FOGO-74 it holds the filesystem port; the build, the
//! processes and the evidence arrive with part A2.

mod fs;

pub use fs::StdFilesystem;
