//! Evals adapter: the suite directory (`evals/`), run records (JSON) and the role pack.
//!
//! Every file the suite refers to must stay inside the evals directory: no `..`, no absolute
//! path, no symlink that leaves it. Files are read with a size cap.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use fogon_core::evals::application::{CaseFile, CaseParser, RecordFile, SuiteError, SuiteSource};
use fogon_core::evals::domain::{BrigadeView, Case, Rubric, RunRecord, ScriptedAgent, printable};
use serde::Deserialize;

mod brief;
mod container;
mod env;
mod grader;
mod image;
mod runner;
mod sink;
mod workspace;

pub use brief::BRIEF_VERSION;
pub use container::{CONTAINER_PATH, ContainerImage, ContainerRun, ContainerWorkspace};
pub use env::{AGENT_ENV_KEYS, RunDirs, agent_env};
pub use grader::{FsGraderWorkspace, GRADER_CONFIG_DIR, GraderRun};
pub use image::{DOCKERFILE, DOCKERIGNORE, image_context};
pub use runner::ScriptedAgentRunner;
pub use sink::FsRecordSink;
pub use workspace::{FsWorkspace, RunDir};

/// Largest suite file read, in bytes.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// The evals directory on disk, with the parser of its text formats.
#[derive(Debug)]
pub struct FsSuite<P> {
    root: PathBuf,
    parser: P,
}

impl<P: CaseParser> FsSuite<P> {
    /// A suite rooted at `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, parser: P) -> Self {
        Self {
            root: root.into(),
            parser,
        }
    }

    /// Reads a file of the suite whose real path, symlinks resolved, is inside the evals
    /// directory. Every listed or named file goes through here.
    fn read_inside(&self, path: &Path) -> Result<String, String> {
        read_confined(&self.root, path)
    }

    fn files(&self, dir: &str, extension: &str) -> Result<Vec<(String, PathBuf)>, SuiteError> {
        let path = self.root.join(dir);
        let unreadable =
            |reason: String| SuiteError(format!("evals: cannot read {}: {reason}", path.display()));
        if let Ok(real) = path.canonicalize()
            && let Ok(root) = self.root.canonicalize()
            && !real.starts_with(&root)
        {
            return Err(unreadable("leaves the evals directory".to_owned()));
        }
        let entries = match std::fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && dir != "cases" => {
                return Ok(Vec::new());
            }
            Err(error) => return Err(unreadable(error.kind().to_string())),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| unreadable(e.kind().to_string()))?;
            let file = entry.path();
            if file.extension().and_then(|e| e.to_str()) == Some(extension)
                && let Some(stem) = file.file_stem().and_then(|s| s.to_str())
            {
                found.push((stem.to_owned(), file));
            }
        }
        found.sort();
        Ok(found)
    }

    fn inside(&self, base: &Path, relative: &str) -> Result<PathBuf, String> {
        let safe = Path::new(relative)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        if relative.is_empty() || !safe {
            return Err("is not a relative path inside the suite".to_owned());
        }
        let path = base.join(relative);
        let root = self
            .root
            .canonicalize()
            .map_err(|_| "suite is unreadable".to_owned())?;
        let real = path.canonicalize().map_err(|_| "not found".to_owned())?;
        if !real.starts_with(&root) {
            return Err("leaves the evals directory".to_owned());
        }
        if path.is_dir() {
            leaving_symlink(&path, &root)?;
        }
        Ok(path)
    }
}

/// Fails when something under `dir` is a symlink that resolves outside `root`.
fn leaving_symlink(dir: &Path, root: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| e.kind().to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let real = path
            .canonicalize()
            .map_err(|_| "a broken symlink".to_owned())?;
        if !real.starts_with(root) {
            return Err("holds a symlink that leaves the evals directory".to_owned());
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            leaving_symlink(&path, root)?;
        }
    }
    Ok(())
}

/// Reads a regular file of at most [`MAX_FILE_BYTES`] as UTF-8.
fn read_text(path: &Path) -> Result<String, String> {
    let reason = |e: std::io::Error| e.kind().to_string();
    let meta = std::fs::metadata(path).map_err(reason)?;
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(reason)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| "not valid UTF-8".to_owned())?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err("file is too large".to_owned());
    }
    Ok(text)
}

/// Reads a file only when its real path, with symlinks resolved, is inside `root`.
///
/// # Errors
/// A one-line reason when the file is unreadable, leaves `root`, or is too large.
pub fn read_confined(root: &Path, path: &Path) -> Result<String, String> {
    let root = root
        .canonicalize()
        .map_err(|_| "suite is unreadable".to_owned())?;
    let real = path.canonicalize().map_err(|e| e.kind().to_string())?;
    if !real.starts_with(&root) {
        return Err("leaves the evals directory".to_owned());
    }
    read_text(&real)
}

fn parse_record(text: &str) -> Result<RunRecord, String> {
    let record: RunRecord = serde_json::from_str(text)
        .map_err(|e| format!("invalid record: {}", printable(&e.to_string())))?;
    // A record anyone can commit: a stored reason is bounded here and printed through `printable`
    // (CISO N6).
    if record
        .judgments
        .iter()
        .any(|j| j.reason.chars().count() > fogon_core::evals::domain::MAX_REASON_CHARS)
    {
        return Err("invalid record: a judgment reason is over 300 characters".to_owned());
    }
    Ok(record)
}

/// Reads one run record.
///
/// # Errors
/// A one-line reason when the file is unreadable or not a valid record.
pub fn read_record(path: &Path) -> Result<RunRecord, String> {
    parse_record(&read_text(path)?)
}

/// Reads every `*.json` record directly inside `dir`, sorted by file name.
///
/// # Errors
/// A one-line reason when the directory or a record cannot be read.
pub fn read_records(dir: &Path) -> Result<Vec<RunRecord>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {}", dir.display(), e.kind()))?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| read_record(path).map_err(|e| format!("{}: {e}", path.display())))
        .collect()
}

impl<P: CaseParser> SuiteSource for FsSuite<P> {
    fn cases(&self) -> Result<Vec<CaseFile>, SuiteError> {
        Ok(self
            .files("cases", "yaml")?
            .into_iter()
            .map(|(name, path)| CaseFile {
                case: self
                    .read_inside(&path)
                    .and_then(|t| self.parser.parse_case(&t)),
                name,
            })
            .collect())
    }

    fn case(&self, id: &str) -> Result<Case, String> {
        let name = Path::new(id).file_name().and_then(|n| n.to_str());
        if name != Some(id) || id.is_empty() {
            return Err(format!("{id:?} is not a case id"));
        }
        let path = self.root.join("cases").join(format!("{id}.yaml"));
        let text = self
            .read_inside(&path)
            .map_err(|e| format!("case {id}: {e}"))?;
        self.parser.parse_case(&text)
    }

    fn rubric(&self) -> Result<Rubric, String> {
        let text = self.read_inside(&self.root.join("rubric.yaml"))?;
        self.parser.parse_rubric(&text)
    }

    fn records(&self) -> Result<Vec<RecordFile>, SuiteError> {
        Ok(self
            .files("records", "json")?
            .into_iter()
            .map(|(name, path)| RecordFile {
                record: self.read_inside(&path).and_then(|t| parse_record(&t)),
                name,
            })
            .collect())
    }

    fn scripted(&self) -> Result<Vec<String>, SuiteError> {
        Ok(self
            .files("scripted", "json")?
            .into_iter()
            .map(|(n, _)| n)
            .collect())
    }

    fn scripted_agent(&self, id: &str) -> Result<ScriptedAgent, String> {
        let name = Path::new(id).file_name().and_then(|n| n.to_str());
        if name != Some(id) || id.is_empty() {
            return Err(format!("{} is not a case id", printable(id)));
        }
        let path = self.root.join("scripted").join(format!("{id}.json"));
        let text = self.read_inside(&path)?;
        serde_json::from_str(&text)
            .map_err(|e| format!("invalid scripted agent: {}", printable(&e.to_string())))
    }

    fn file_problems(&self, case: &Case) -> Vec<String> {
        let case_dir = self.root.join("cases").join(&case.id);
        let mut refs = vec![(
            "description_file".to_owned(),
            &case_dir,
            case.issue.description_file.as_str(),
        )];
        for comment in &case.issue.comments {
            refs.push(("comment file".to_owned(), &case_dir, comment.file.as_str()));
        }
        if let Some(overlay) = case.branch.as_ref().and_then(|b| b.overlay.as_deref()) {
            refs.push(("overlay".to_owned(), &case_dir, overlay));
        }
        let fixtures = self.root.join("fixtures");
        refs.push(("fixture".to_owned(), &fixtures, case.fixture.as_str()));
        refs.into_iter()
            .filter_map(|(what, base, relative)| {
                let shown: String = printable(relative).chars().take(80).collect();
                self.inside(base, relative)
                    .err()
                    .map(|reason| format!("{what} {shown}: {reason}"))
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct Workflow {
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    status_key: String,
    #[serde(default)]
    handler: Option<String>,
}

/// Reads the role pack (`<roles>/<role>/ROLE.md`) and the workflow template.
///
/// # Errors
/// A one-line reason naming the path that cannot be read or parsed.
pub fn read_brigade(roles: &Path, workflow: &Path) -> Result<BrigadeView, String> {
    let entries =
        std::fs::read_dir(roles).map_err(|e| format!("{}: {}", roles.display(), e.kind()))?;
    let mut view = BrigadeView::default();
    for entry in entries.flatten() {
        if entry.path().join("ROLE.md").is_file()
            && let Some(name) = entry.file_name().to_str()
        {
            view.roles.insert(name.to_owned());
        }
    }
    let text = read_text(workflow).map_err(|e| format!("{}: {e}", workflow.display()))?;
    let parsed: Workflow = serde_json::from_str(&text)
        .map_err(|e| format!("{}: invalid workflow: {e}", workflow.display()))?;
    let mut handled: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for step in parsed.steps {
        view.statuses.insert(step.status_key.clone());
        if let Some(role) = step.handler {
            handled.entry(role).or_default().insert(step.status_key);
        }
    }
    view.handled = handled;
    Ok(view)
}
