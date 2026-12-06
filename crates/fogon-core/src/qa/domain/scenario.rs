use std::collections::BTreeMap;

use serde::Deserialize;

/// A QA scenario, schema version 1. Unknown keys are refused when it is parsed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Schema version; only `1` exists.
    pub version: u32,
    /// `[a-z0-9-]`, 1 to 63 characters, unique among the scenarios of one run.
    pub name: String,
    /// Emulators started from the same build.
    #[serde(default)]
    pub emulators: Emulators,
    /// Files copied into the scenario's temporary directory before the steps.
    #[serde(default)]
    pub files: Vec<FileCopy>,
    /// Git repositories created in the temporary directory.
    #[serde(default)]
    pub repos: Vec<RepoFixture>,
    /// Names in the step's private `bin/`, pointing to built binaries.
    #[serde(default)]
    pub path_links: BTreeMap<String, String>,
    /// Environment of every step (allowlisted keys only).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// The emulators of a scenario.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emulators {
    /// The Multica emulator.
    pub multica: Option<MulticaEmulator>,
    /// The provider CLI emulator (needs part B).
    pub provider: Option<ProviderEmulator>,
}

/// The Multica emulator and its seed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MulticaEmulator {
    /// Seed file, relative to the checkout being run.
    pub seed: String,
}

/// The provider emulator and its script.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderEmulator {
    /// Script file, relative to the checkout being run.
    pub script: String,
}

/// A file copied from the checkout into the temporary directory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileCopy {
    /// Destination, relative to the temporary directory.
    pub to: String,
    /// Source, relative to the checkout.
    pub from: String,
    /// Octal mode such as `0600`.
    pub mode: Option<String>,
}

/// A git repository the runner creates (never fetched).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoFixture {
    /// Location, relative to the temporary directory.
    pub at: String,
    /// `origin` URL: `https://` or SSH. Only written to `.git/config`.
    pub origin: String,
}

/// One command of a scenario.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Human name of the step.
    pub name: String,
    /// The program (a binary of the build) and its arguments. Never run through a shell.
    pub run: Vec<String>,
    /// Working directory, relative to the temporary directory.
    pub cwd: Option<String>,
    /// Run under a pseudo-terminal (needs part B).
    #[serde(default)]
    pub tty: bool,
    /// Lines written to the step's input (needs part B).
    #[serde(default)]
    pub input: Vec<Input>,
    /// Send SIGINT after this many milliseconds (needs part B).
    pub interrupt_after_ms: Option<u64>,
    /// Timeout in seconds: 1 to 300, default 30.
    pub timeout_s: Option<u32>,
    /// What the step must do; without it the step is evidence only.
    pub expect: Option<Expectation>,
}

/// One input line, optionally sent only after some output appears.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Input {
    /// A line sent right after the previous one.
    Line(String),
    /// A line sent once `wait_for` shows in the output.
    Wait(WaitLine),
}

/// An input line that waits for some output first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitLine {
    /// Text to wait for.
    pub wait_for: Option<String>,
    /// The line to send.
    pub line: String,
}

/// Expectations on a step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// Expected exit code.
    pub exit: Option<i32>,
    /// Text stdout must contain.
    #[serde(default)]
    pub stdout_contains: Vec<String>,
    /// Text stdout must not contain.
    #[serde(default)]
    pub stdout_not_contains: Vec<String>,
    /// Whether stderr must be empty.
    #[serde(default)]
    pub stderr_empty: bool,
}
