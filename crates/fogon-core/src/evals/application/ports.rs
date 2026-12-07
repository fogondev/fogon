//! Ports of the evals context.

use crate::evals::domain::{Case, Rubric, RunRecord, ScriptedAgent};

/// The suite directory cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SuiteError(pub String);

/// Parses the text formats of the suite (implemented by the YAML adapter).
pub trait CaseParser {
    /// Parses a case file.
    ///
    /// # Errors
    /// A one-line reason when the text is not a valid case.
    fn parse_case(&self, text: &str) -> Result<Case, String>;

    /// Parses the rubric file.
    ///
    /// # Errors
    /// A one-line reason when the text is not a valid rubric.
    fn parse_rubric(&self, text: &str) -> Result<Rubric, String>;
}

/// A case file, parsed or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseFile {
    /// The file name without its extension.
    pub name: String,
    /// The case, or why it is invalid.
    pub case: Result<Case, String>,
}

/// A committed record, parsed or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordFile {
    /// The file name without its extension.
    pub name: String,
    /// The record, or why it is invalid.
    pub record: Result<RunRecord, String>,
}

/// Where the suite lives.
pub trait SuiteSource {
    /// Every case file, sorted by name.
    ///
    /// # Errors
    /// [`SuiteError`] when the directory cannot be read.
    fn cases(&self) -> Result<Vec<CaseFile>, SuiteError>;

    /// One case by id.
    ///
    /// # Errors
    /// A one-line reason when it is missing or invalid.
    fn case(&self, id: &str) -> Result<Case, String>;

    /// The rubric.
    ///
    /// # Errors
    /// A one-line reason when it is missing or invalid.
    fn rubric(&self) -> Result<Rubric, String>;

    /// Every committed record, sorted by name.
    ///
    /// # Errors
    /// [`SuiteError`] when the directory cannot be read.
    fn records(&self) -> Result<Vec<RecordFile>, SuiteError>;

    /// The case ids of the scripted agents.
    ///
    /// # Errors
    /// [`SuiteError`] when the directory cannot be read.
    fn scripted(&self) -> Result<Vec<String>, SuiteError>;

    /// The scripted agent of a case.
    ///
    /// # Errors
    /// A one-line reason when it is missing or invalid.
    fn scripted_agent(&self, id: &str) -> Result<ScriptedAgent, String>;

    /// Problems with the files a case refers to: missing, outside the suite, or a symlink that
    /// leaves it.
    fn file_problems(&self, case: &Case) -> Vec<String>;
}

/// What the eval container's installer writes for a role (FOGO-59 E9, N15). The host renders it
/// from the same permissions source before `docker run`, so that after the turn it can tell
/// whether the agent changed what was installed.
pub trait InstallRenderer {
    /// The permissions source of `role`, written to `config/` for the container to install from.
    ///
    /// # Errors
    /// A one-line reason when the role has no permissions.
    fn source(&self, role: &str) -> Result<String, String>;

    /// The files the installer writes for `role` under `config/`: the path relative to `config/`
    /// and the exact content. Files Claude Code writes later (sessions, caches) are not listed.
    ///
    /// # Errors
    /// A one-line reason when the role has no permissions.
    fn expected(&self, role: &str) -> Result<Vec<(String, String)>, String>;
}
