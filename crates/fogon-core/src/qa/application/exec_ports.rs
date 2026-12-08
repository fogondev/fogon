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

    /// Makes `name` in the sandbox's private `bin/` a symlink to the built executable `target`.
    ///
    /// # Errors
    /// A one-line reason.
    fn link(&self, name: &str, target: &Path) -> Result<(), String>;

    /// Creates the git repository `at` (relative to the directory): `git init`, one empty commit
    /// and `origin` set, with the system git, the sandbox's own `HOME` and no system or caller
    /// configuration. The origin is only written to `.git/config`, never contacted.
    ///
    /// # Errors
    /// A one-line reason: a symlink on the way, a destination that exists, or git failing.
    fn init_repo(&self, at: &str, origin: &str) -> Result<(), String>;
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

    /// `(path, replacement)` pairs for the build log: the places the build's environment names
    /// (`CARGO_HOME` as `{cargo_home}`, `RUSTUP_HOME` as `{rustup_home}`, the system temporary
    /// directory as `{tmp}`), so the log shows no machine path.
    fn log_paths(&self) -> Vec<(String, String)> {
        Vec::new()
    }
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
    /// Run under a pseudo-terminal: the output is the terminal transcript, in `stdout`.
    pub tty: bool,
    /// Lines written to the step's input, in order, placeholders already rendered.
    pub input: Vec<InputLine>,
    /// Interrupt (Ctrl-C) after this long.
    pub interrupt_after: Option<Duration>,
}

/// One line of a step's input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputLine {
    /// Send only after this text shows in the output after the previous match.
    pub wait_for: Option<String>,
    /// The line, without its line end.
    pub line: String,
}

/// A running emulator. Dropping it stops it.
pub trait Emulator {
    /// `http://127.0.0.1:<port>` over TCP; `http://localhost` when it listens on a Unix socket.
    fn url(&self) -> &str;
    /// The seed's placeholder token.
    fn token(&self) -> &str;
    /// The absolute path of the Unix socket it listens on, `None` over TCP. Steps reach it
    /// through `FOGON_MULTICA_SOCKET`, which only the runner sets.
    fn socket(&self) -> Option<&Path> {
        None
    }
}

/// Runs processes in their own process groups.
pub trait ProcessRunner {
    /// Starts the Multica emulator from a built binary and a seed, with a cleared environment;
    /// refuses a first line that is not `listening on http://127.0.0.1:<port>` (or, for a runner
    /// that uses Unix sockets, exactly `listening on unix:<the path it gave>`). It stays in the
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

/// Where the code the runner builds comes from: the project's repository, fetched by the runner
/// itself into a clone only it can write (behavior 11). QA's own checkouts are never built.
pub trait Source {
    /// The home repository URL of `project`, from the machine's `~/.fogon/factory.yaml`.
    ///
    /// # Errors
    /// A one-line reason: no such file or project.
    fn home_url(&self, project: &str) -> Result<String, String>;

    /// The commit `refs/heads/<branch>` points to on the remote right now. Every later step uses
    /// this SHA, never the ref.
    ///
    /// # Errors
    /// A one-line reason.
    fn tip(&self, url: &str, branch: &str) -> Result<String, String>;

    /// A new private clone of `url` holding the commit `sha` and what it reaches. Dropping it
    /// removes its directory.
    ///
    /// # Errors
    /// A one-line reason.
    fn fetch(&self, url: &str, sha: &str) -> Result<Box<dyn SourceClone>, String>;
}

/// What a clone looks like, for the check before and after the build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneState {
    /// The commit `HEAD` is at.
    pub head: String,
    /// The tree object of the commit the clone was made for.
    pub tree: String,
    /// The paths `git status` lists, ignored ones included.
    pub status: Vec<String>,
}

/// A clone made by [`Source::fetch`].
pub trait SourceClone {
    /// Its directory, in the system temporary directory.
    fn path(&self) -> &Path;

    /// Whether `commit` is `tip` or an ancestor of it.
    ///
    /// # Errors
    /// A one-line reason.
    fn contains(&self, commit: &str, tip: &str) -> Result<bool, String>;

    /// The files under `.fogon/` in the tree of `commit`.
    ///
    /// # Errors
    /// A one-line reason.
    fn fogon_files(&self, commit: &str) -> Result<Vec<String>, String>;

    /// Checks `commit` out, detached.
    ///
    /// # Errors
    /// A one-line reason.
    fn checkout(&self, commit: &str) -> Result<(), String>;

    /// The state of the clone, with the tree of `commit`.
    ///
    /// # Errors
    /// A one-line reason.
    fn state(&self, commit: &str) -> Result<CloneState, String>;
}
