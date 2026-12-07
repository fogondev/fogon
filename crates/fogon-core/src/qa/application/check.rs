use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use super::ports::{PathKind, QaFilesystem, ScenarioParser};
use crate::qa::domain::{Refusal, ValidatedScenario, is_evidence_name, is_issue_branch, validate};
use crate::shared::domain::quote;

/// Largest scenario file accepted, in bytes.
pub(super) const MAX_SCENARIO_BYTES: usize = 64 * 1024;

/// The arguments of `fogon qa run`.
#[derive(Debug, Clone)]
pub struct RunRequest {
    /// Scenario files.
    pub scenarios: Vec<PathBuf>,
    /// The checkout to build and run.
    pub repo: PathBuf,
    /// The commit `repo` must be at.
    pub commit: String,
    /// The evidence directory.
    pub out: PathBuf,
    /// A second checkout to compare against, with its commit.
    pub base: Option<(PathBuf, String)>,
    /// The project of the machine's `~/.fogon/factory.yaml` whose repository is built.
    pub project: String,
    /// The branch `commit` must be on: `fogon/<KEY>`.
    pub branch: String,
}

/// Checks everything about a request that needs no build and creates nothing: the commits'
/// shape, the checkout locations, every scenario file, the scenarios themselves and their sources
/// against every checkout. Returns the validated scenarios, or the first refusal.
///
/// # Errors
/// The first [`Refusal`]; the caller exits 2 with it.
pub fn check_request(
    request: &RunRequest,
    fs: &dyn QaFilesystem,
    parser: &dyn ScenarioParser,
) -> Result<Vec<ValidatedScenario>, Refusal> {
    if !is_issue_branch(&request.branch) {
        return Err(Refusal::new(
            "--branch must be the branch of an issue: fogon/<KEY>-<number>",
        ));
    }
    let name = request.out.file_name().and_then(|n| n.to_str());
    if !name.is_some_and(is_evidence_name) {
        return Err(Refusal::new(
            "--out: the last component must be lowercase letters, digits and dashes",
        ));
    }
    for commit in std::iter::once(&request.commit).chain(request.base.iter().map(|(_, c)| c)) {
        if !(7..=40).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Refusal::new("a commit must be 7 to 40 hexadecimal digits"));
        }
    }
    let checkouts = checkouts(request, fs)?;
    if request.scenarios.is_empty() {
        return Err(Refusal::new("no scenario file given"));
    }
    let mut names = BTreeSet::new();
    let mut validated = Vec::new();
    for file in &request.scenarios {
        let scenario = read_one(file, &checkouts, fs, parser)?;
        let name = scenario.scenario().name.clone();
        if !names.insert(name.clone()) {
            return Err(Refusal::new(format!(
                "scenario {}: name: used by more than one scenario of this run",
                quote(&name)
            )));
        }
        for (field, source) in scenario.sources() {
            for root in &checkouts {
                check_source(&name, &field, source, root, fs)?;
            }
        }
        validated.push(scenario);
    }
    Ok(validated)
}

/// The canonical checkouts (`--repo` first), inside the working directory and not nested.
fn checkouts(request: &RunRequest, fs: &dyn QaFilesystem) -> Result<Vec<PathBuf>, Refusal> {
    let cwd = fs.working_dir().map_err(Refusal::new)?;
    let mut roots = Vec::new();
    let named = std::iter::once(("--repo", &request.repo))
        .chain(request.base.iter().map(|(path, _)| ("--base", path)));
    for (flag, path) in named {
        let root = fs
            .canonicalize(path)
            .map_err(|reason| Refusal::new(format!("{flag}: {reason}")))?;
        if root == cwd || !root.starts_with(&cwd) {
            return Err(Refusal::new(format!(
                "{flag} must be a directory inside the working directory"
            )));
        }
        if fs.kind(&root) != PathKind::Dir {
            return Err(Refusal::new(format!("{flag} is not a directory")));
        }
        roots.push(root);
    }
    if let [repo, base] = roots.as_slice()
        && (base.starts_with(repo) || repo.starts_with(base))
    {
        return Err(Refusal::new(
            "--base and --repo must not contain one another",
        ));
    }
    Ok(roots)
}

fn read_one(
    file: &Path,
    checkouts: &[PathBuf],
    fs: &dyn QaFilesystem,
    parser: &dyn ScenarioParser,
) -> Result<ValidatedScenario, Refusal> {
    let shown = quote(&file.display().to_string());
    let refuse = |reason: &str| Refusal::new(format!("scenario file {shown}: {reason}"));
    if fs.kind(file) != PathKind::File {
        return Err(refuse("must be a regular file, not a symlink"));
    }
    let canonical = fs.canonicalize(file).map_err(|reason| refuse(&reason))?;
    if !checkouts.iter().any(|root| canonical.starts_with(root)) {
        return Err(refuse("is outside the checkouts"));
    }
    let text = fs
        .read_scenario(&canonical, MAX_SCENARIO_BYTES)
        .map_err(|reason| refuse(&reason))?;
    let scenario = parser
        .parse_scenario(&text)
        .map_err(|reason| refuse(&reason))?;
    validate(&scenario).map_err(|mut refusals| refusals.swap_remove(0))
}

/// Rule 2 on the filesystem: every component of the source, from the checkout down, exists, is
/// not a symlink, and the last one is a regular file that canonicalizes inside the checkout.
fn check_source(
    scenario: &str,
    field: &str,
    source: &str,
    root: &Path,
    fs: &dyn QaFilesystem,
) -> Result<(), Refusal> {
    let refuse =
        |reason: &str| Refusal::new(format!("scenario {}: {field}: {reason}", quote(scenario)));
    let mut current = root.to_path_buf();
    for component in Path::new(source).components() {
        let Component::Normal(part) = component else {
            return Err(refuse("must be a plain relative path"));
        };
        current.push(part);
        match fs.kind(&current) {
            PathKind::Symlink => return Err(refuse("is a symlink or reached through one")),
            PathKind::Missing => return Err(refuse("does not exist")),
            _ => {}
        }
    }
    if fs.kind(&current) != PathKind::File {
        return Err(refuse("is not a regular file"));
    }
    match fs.canonicalize(&current) {
        Ok(real) if real.starts_with(root) => Ok(()),
        _ => Err(refuse("is outside the checkout")),
    }
}
