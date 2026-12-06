use std::path::{Path, PathBuf};

use crate::qa::domain::Scenario;

/// What a path is, without following a symlink at its last component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// Nothing there.
    Missing,
    /// A regular file.
    File,
    /// A directory.
    Dir,
    /// A symbolic link.
    Symlink,
    /// Anything else.
    Other,
}

/// The filesystem as the runner needs it to check a request. Read-only: nothing is created.
pub trait QaFilesystem {
    /// The runner's current working directory, canonicalized.
    ///
    /// # Errors
    /// A one-line reason.
    fn working_dir(&self) -> Result<PathBuf, String>;

    /// The canonical form of `path` (symlinks resolved).
    ///
    /// # Errors
    /// A one-line reason, for example when the path does not exist.
    fn canonicalize(&self, path: &Path) -> Result<PathBuf, String>;

    /// The kind of `path`, not following a symlink at its last component.
    fn kind(&self, path: &Path) -> PathKind;

    /// Reads a scenario file: a regular file that is not a symlink, opened once and checked
    /// against the path after opening, read at most `max_bytes` (a longer file is refused).
    ///
    /// # Errors
    /// A one-line reason.
    fn read_scenario(&self, path: &Path, max_bytes: usize) -> Result<String, String>;
}

/// Parses the text of a scenario file into the model. Unknown keys, YAML aliases and anything
/// beyond schema version 1's shape are errors; the message never holds a value from the file.
pub trait ScenarioParser {
    /// Parses `text`.
    ///
    /// # Errors
    /// A one-line reason.
    fn parse_scenario(&self, text: &str) -> Result<Scenario, String>;
}
