//! QA runner (D53): declarative scenarios run against binaries built from the reviewed commit.
//!
//! This context holds the scenario model, its validation and the confinement rules that keep a
//! hostile scenario from becoming execution or a write outside its temporary directory. No I/O
//! here: files are reached through the [`application::QaFilesystem`] port and YAML through
//! [`application::ScenarioParser`].

pub mod application;
pub mod domain;
