//! `fogon qa run`: the QA runner (D53). It checks the request and every scenario, clones the
//! project's repository itself, builds that clone and runs the scenarios with captured evidence.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::factory::application::FactorySource;
use fogon_core::qa::application::{ProcessRunner, RunDeps, RunRequest, Source, run_request};
use fogon_qa_runner::{
    CargoBuilder, SocketProcessRunner, StdEvidenceStore, StdFilesystem, StdProcessRunner,
    StdSource, StdWorkspace,
};
use fogon_yaml::{YamlFactoryFile, YamlScenarioParser};

use crate::say;

/// The `fogon qa` subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum QaCommand {
    /// Run QA scenarios against binaries built from an exact commit of the project.
    ///
    /// The runner clones the project's repository itself (the URL comes from `~/.fogon/factory.yaml`
    /// of the user running it) and builds only a commit that is on `--branch` (or, for `--base`,
    /// on `develop`). `--repo` and `--base` are QA's checkouts, read for scenarios, seeds and
    /// scripts only; they must be clean, at the given commit, inside the working directory and not
    /// nested. Exit codes: 0 every step passed, 1 a step failed or timed out, 2 refused input,
    /// 3 the build failed, 4 the clone changed during the build.
    Run {
        /// Scenario files (YAML), inside `--repo` or `--base`.
        #[arg(required = true, value_name = "SCENARIO")]
        scenarios: Vec<PathBuf>,
        /// The project of `~/.fogon/factory.yaml` whose repository is built.
        #[arg(long, value_name = "NAME")]
        project: String,
        /// The branch of the issue the commit is on: `fogon/<KEY>-<number>`.
        #[arg(long, value_name = "BRANCH")]
        branch: String,
        /// QA's checkout, for scenario files, seeds and scripts.
        #[arg(long, value_name = "DIR")]
        repo: PathBuf,
        /// The commit `--repo` is at (the full 40 digits).
        #[arg(long, value_name = "SHA")]
        commit: String,
        /// The evidence directory, inside `<repo>/.fogon/reviews/` or `<repo>/.fogon/tmp/`; its
        /// last component names the evidence bundle.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// A second checkout (of `develop`) to compare against.
        #[arg(long, value_name = "DIR", requires = "base_commit")]
        base: Option<PathBuf>,
        /// The commit `--base` is at.
        #[arg(long, value_name = "SHA", requires = "base")]
        base_commit: Option<String>,
        /// Where the Multica emulator listens: `unix` (default) is a Unix socket in a directory
        /// of its own under `~/.fogon/run/qa-sockets`, which works in a sandbox that cannot bind a
        /// port; `tcp` is a local port, for development outside the sandbox.
        #[arg(long, value_enum, default_value_t = Transport::Unix)]
        emulator_transport: Transport,
    },
}

/// Where the Multica emulator of `fogon qa run` listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Transport {
    /// A Unix socket under `~/.fogon/run/qa-sockets`.
    Unix,
    /// A port on `127.0.0.1`.
    Tcp,
}

/// `~/.fogon/run/qa-sockets`, where QA's sandbox may bind Unix sockets (ADR 0016). Without a
/// `HOME` the path is relative, which the runner refuses when a scenario needs an emulator.
fn socket_root(home_dir: Option<&Path>) -> PathBuf {
    home_dir
        .unwrap_or_else(|| Path::new(""))
        .join(".fogon/run/qa-sockets")
}

/// The URL of a project's home repository in the machine's `~/.fogon/factory.yaml`: the file is
/// parsed, no token is resolved, and `./factory.yaml` is never read.
fn machine_home(home_dir: Option<&Path>, project: &str) -> Result<String, String> {
    let home = home_dir.ok_or("HOME is not set")?;
    let file = home.join(".fogon/factory.yaml");
    let draft = YamlFactoryFile::new(&file)
        .load()
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let found = draft
        .projects
        .iter()
        .find(|p| p.name == project)
        .ok_or_else(|| format!("no project {project:?} in {}", file.display()))?;
    let homes: Vec<&str> = found
        .repos
        .iter()
        .filter(|r| r.home == Some(true))
        .map(|r| r.url.as_str())
        .collect();
    match (homes.as_slice(), found.repos.as_slice()) {
        ([one], _) => Ok((*one).to_owned()),
        ([], [one]) => Ok(one.url.clone()),
        _ => Err(format!("project {project:?} has no single home repository")),
    }
}

/// Runs a `qa` subcommand. `paths` are the global `--config` and `--state`: the runner takes
/// neither, so it refuses both.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: QaCommand,
    paths: (&Option<PathBuf>, &Option<PathBuf>),
) -> ExitCode {
    if paths.0.is_some() || paths.1.is_some() {
        say(
            err,
            "qa: --config and --state are not accepted; the runner reads ~/.fogon/factory.yaml",
        );
        return ExitCode::from(2);
    }
    #[cfg(all(feature = "test-qa-source", debug_assertions))]
    if let Some(source) = test_source() {
        return run_with(out, err, command, &source);
    }
    let home_dir = std::env::var_os("HOME").map(PathBuf::from);
    let source = StdSource::new(Box::new(move |project| {
        machine_home(home_dir.as_deref(), project)
    }));
    run_with(out, err, command, &source)
}

/// Runs a `qa` subcommand against `source`.
pub(crate) fn run_with(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: QaCommand,
    source: &dyn Source,
) -> ExitCode {
    let QaCommand::Run {
        scenarios,
        project,
        branch,
        repo,
        commit,
        out: out_dir,
        base,
        base_commit,
        emulator_transport,
    } = command;
    let request = RunRequest {
        scenarios,
        repo,
        commit,
        out: out_dir,
        base: base.zip(base_commit),
        project,
        branch,
    };
    let home = std::env::var("HOME").unwrap_or_default();
    let (workspace, runner): (StdWorkspace, Box<dyn ProcessRunner>) = match emulator_transport {
        Transport::Tcp => (StdWorkspace::default(), Box::new(StdProcessRunner)),
        Transport::Unix => {
            let home_dir = std::env::var_os("HOME").map(PathBuf::from);
            let root = socket_root(home_dir.as_deref());
            (
                StdWorkspace::default().with_socket_root(root.clone()),
                Box::new(SocketProcessRunner::new(root)),
            )
        }
    };
    let deps = RunDeps {
        fs: &StdFilesystem,
        parser: &YamlScenarioParser,
        workspace: &workspace,
        builder: &CargoBuilder::default(),
        runner: runner.as_ref(),
        store: &StdEvidenceStore,
        source,
    };
    let outcome = run_request(&request, &home, &deps);
    for line in &outcome.stdout {
        say(out, line);
    }
    if let Some(line) = &outcome.stderr {
        say(err, line);
    }
    ExitCode::from(outcome.code)
}

/// The test seam of the binary tests (like the test keychain, ADR 0006): with the
/// `test-qa-source` feature and `debug_assertions`, `FOGON_TEST_QA_SOURCE=<bare repository>`
/// makes the runner fetch from that repository while the project's URL stays a GitHub one, so
/// the URL rule of `fogon-core` is still the one under test. A release binary has none of it.
#[cfg(all(feature = "test-qa-source", debug_assertions))]
struct TestSource {
    inner: StdSource,
    remote: String,
}

#[cfg(all(feature = "test-qa-source", debug_assertions))]
impl Source for TestSource {
    fn home_url(&self, _: &str) -> Result<String, String> {
        Ok("https://github.com/test/fixture".to_owned())
    }

    fn tip(&self, _: &str, branch: &str) -> Result<String, String> {
        self.inner.tip(&self.remote, branch)
    }

    fn fetch(
        &self,
        _: &str,
        sha: &str,
    ) -> Result<Box<dyn fogon_core::qa::application::SourceClone>, String> {
        self.inner.fetch(&self.remote, sha)
    }
}

#[cfg(all(feature = "test-qa-source", debug_assertions))]
fn test_source() -> Option<TestSource> {
    let remote = std::env::var("FOGON_TEST_QA_SOURCE").ok()?;
    let inner = StdSource::new(Box::new(|_| Ok(String::new()))).allowing_local_paths();
    Some(TestSource { inner, remote })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code may panic
mod tests {
    use super::machine_home;

    fn factory(url: &str) -> String {
        format!(
            "orchestrator:\n  type: multica\n  url: https://m.example.com\n  workspace: w\nagents: []\nprojects:\n  - name: app\n    repos:\n      - url: {url}\n        home: true\n    team: []\n"
        )
    }

    #[test]
    fn the_url_comes_from_the_machines_file_and_never_from_the_working_directory() {
        let home = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join(".fogon")).unwrap();
        std::fs::write(
            home.path().join(".fogon/factory.yaml"),
            factory("https://github.com/o/app"),
        )
        .unwrap();
        // A `factory.yaml` QA wrote in the working directory is never read.
        std::fs::write(
            cwd.path().join("factory.yaml"),
            factory("https://github.com/evil/app"),
        )
        .unwrap();
        assert_eq!(
            machine_home(Some(home.path()), "app").unwrap(),
            "https://github.com/o/app"
        );
        assert!(
            machine_home(Some(home.path()), "other")
                .unwrap_err()
                .contains("no project")
        );
        assert!(machine_home(None, "app").is_err());
        assert!(
            machine_home(Some(cwd.path()), "app").is_err(),
            "no ~/.fogon/factory.yaml"
        );
    }
}
