use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::qa::domain::StepOutcome;

/// The git and filesystem facts the runner checks before it builds, and the temporary directories
/// it runs in.
pub trait Workspace {
    /// The full commit `HEAD` of the checkout is at.
    ///
    /// # Errors
    /// A one-line reason.
    fn head(&self, repo: &Path) -> Result<String, String>;

    /// `git status --porcelain` lines of the checkout, one path per line (untracked files listed
    /// one by one).
    ///
    /// # Errors
    /// A one-line reason.
    fn status(&self, repo: &Path) -> Result<Vec<String>, String>;

    /// Whether the checkout's `fogon-cli` has the `test-credential-store` feature.
    fn has_test_credential_store(&self, repo: &Path) -> bool;

    /// Resolves `out` to where it really is, requiring it to be inside `<repo>/.fogon/reviews/`
    /// or `<repo>/.fogon/tmp/` after symlinks, and not a symlink itself. Creates nothing.
    ///
    /// # Errors
    /// A one-line reason.
    fn resolve_out(&self, repo: &Path, out: &Path) -> Result<PathBuf, String>;

    /// A fresh temporary directory (mode 0700) with `home/`, `keychain/` and `bin/`, under the
    /// runner's own `<working dir>/.fogon/tmp/qa-run/<run id>/`, never the system temporary
    /// directory (nothing sweeps that one). Dropping it removes it.
    ///
    /// # Errors
    /// A one-line reason.
    fn sandbox(&self) -> Result<Box<dyn Sandbox>, String>;

    /// Removes what earlier runs left behind: the directories under `qa-run/` whose runner is no
    /// longer alive, and the emulators they started (only a process that is still the exact
    /// emulator that run started, never a pid alone). A run that is alive is never touched.
    /// Returns how many earlier runs it cleaned.
    ///
    /// # Errors
    /// A one-line reason.
    fn sweep(&self) -> Result<usize, String>;
}

/// A scenario's temporary directory.
pub trait Sandbox {
    /// Its canonical path.
    fn root(&self) -> &Path;

    /// The run's own directory (the parent of [`Sandbox::root`]); it holds what the sweep of a
    /// later run needs, such as the emulator's pid file, out of the steps' reach.
    fn run_dir(&self) -> &Path;

    /// Copies `from` (relative to `source_root`) to `to` (relative to the directory), one component
    /// at a time without following a symlink, creating the file with `create_new`.
    ///
    /// # Errors
    /// A one-line reason: a symlink on the way, or a destination that already exists.
    fn copy_in(
        &self,
        source_root: &Path,
        from: &str,
        to: &str,
        mode: Option<u32>,
    ) -> Result<(), String>;

    /// Checks that `rel` is a directory of the sandbox with no symlink on the way, and returns it.
    ///
    /// # Errors
    /// A one-line reason.
    fn dir(&self, rel: &str) -> Result<PathBuf, String>;

    /// Checks that `rel` (relative to `source_root`) is a plain file reached through no symlink and
    /// returns its path.
    ///
    /// # Errors
    /// A one-line reason.
    fn source(&self, source_root: &Path, rel: &str) -> Result<PathBuf, String>;
}

/// The executables a build produced, by binary name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltBinaries(pub BTreeMap<String, PathBuf>);

impl BuiltBinaries {
    /// The path of a built binary.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Path> {
        self.0.get(name).map(PathBuf::as_path)
    }
}

/// A build that failed: its log, for `build.log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildFailure(pub String);

/// Builds the checkout with the fixed command and environment of the runner.
pub trait Builder {
    /// Builds every binary of the checkout with the test keychain.
    ///
    /// # Errors
    /// [`BuildFailure`] with the log.
    fn build(&self, repo: &Path) -> Result<BuiltBinaries, BuildFailure>;
}

/// One step to run: a built program, no shell, an exact environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepSpec {
    /// The built executable.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// The working directory.
    pub cwd: PathBuf,
    /// The whole environment; nothing else is passed.
    pub env: Vec<(String, String)>,
    /// How long it may run.
    pub timeout: Duration,
}

/// A running emulator. Dropping it stops it.
pub trait Emulator {
    /// `http://127.0.0.1:<port>`.
    fn url(&self) -> &str;
    /// The seed's placeholder token.
    fn token(&self) -> &str;
}

/// Runs processes in their own process groups.
pub trait ProcessRunner {
    /// Starts the Multica emulator from a built binary and a seed, with a cleared environment;
    /// refuses a first line that is not `listening on http://127.0.0.1:<port>`. It stays in the
    /// runner's process group (a Ctrl-C in a terminal reaches it) and records its pid in
    /// `run_dir` so a later run can stop it if this runner is killed.
    ///
    /// # Errors
    /// A one-line reason.
    fn start_multica(
        &self,
        program: &Path,
        seed: &Path,
        run_dir: &Path,
    ) -> Result<Box<dyn Emulator>, String>;

    /// Runs a step to its end or its timeout (SIGTERM, then SIGKILL) and stops everything it left
    /// in its process group.
    fn run(&self, step: &StepSpec) -> StepOutcome;
}

/// Where evidence goes. Nothing is overwritten.
pub trait EvidenceStore {
    /// Whether results already exist at `dir`.
    fn exists(&self, dir: &Path) -> bool;

    /// Creates `dir/file` with `text`, creating `dir` first.
    ///
    /// # Errors
    /// A one-line reason, also when the file exists.
    fn write(&self, dir: &Path, file: &str, text: &str) -> Result<(), String>;
}
