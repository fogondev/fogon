//! Projects that live in a folder (D93, D94): `.fogon/project.yaml` of a repository, the list of
//! opened folders `~/.fogon/folders.yaml`, and the disk adapters of the core's ports for both.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{
    FactorySourceError, Files, FolderProbe, FolderProject, PROJECT_FILE, ProjectFolders,
};
use fogon_core::factory::domain::ProjectDraft;
use serde_saphyr::Error;

use crate::atomic::{self, Failure};
use crate::dto::{FolderEntryDto, FoldersFileDto, ProjectFileDto};
use crate::render::quoted;
use crate::{MAX_FILE_BYTES, errors, options};

/// The file name of the list, inside `~/.fogon/`.
const LIST_FILE: &str = "folders.yaml";

/// What `.git/config` and `.git/refs/remotes/origin/HEAD` may weigh.
const MAX_GIT_TEXT: u64 = 64 * 1024;

fn malformed(location: &str, message: &str) -> FactorySourceError {
    FactorySourceError::Malformed {
        location: location.to_owned(),
        line: None,
        column: None,
        message: message.to_owned(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(
    location: &str,
    text: &str,
) -> Result<T, FactorySourceError> {
    serde_saphyr::from_str_with_options(text, options())
        .map_err(|error: Error| errors::map(location, &error))
}

/// Parses the text of a `.fogon/project.yaml`; `location` only names it in errors.
///
/// The file holds the fields of one `projects[]` entry of `factory.yaml` and `schema: 1`.
///
/// # Errors
/// [`FactorySourceError::Malformed`] when the text is not a valid project file.
pub fn parse_project(location: &str, text: &str) -> Result<ProjectDraft, FactorySourceError> {
    let dto: ProjectFileDto = parse(location, text)?;
    if dto.schema != 1 {
        return Err(malformed(location, "unsupported schema (only 1 is known)"));
    }
    Ok(dto.into_draft())
}

/// The text of a `.fogon/project.yaml` for the draft; reading it back gives the same draft.
#[must_use]
pub fn render_project(project: &ProjectDraft) -> String {
    let mut out = String::from(
        "# The project, versioned with the repository (D94). Written by fogon; edit freely.\nschema: 1\n",
    );
    let _ = writeln!(out, "name: {}", quoted(&project.name));
    if project.repos.is_empty() {
        out.push_str("repos: []\n");
    } else {
        out.push_str("repos:\n");
    }
    for repo in &project.repos {
        let _ = writeln!(out, "  - url: {}", quoted(&repo.url));
        if let Some(home) = repo.home {
            let _ = writeln!(out, "    home: {home}");
        }
    }
    if let Some(profile) = &project.agent_profile {
        let _ = writeln!(out, "agent_profile: {}", quoted(profile));
    }
    if !project.done_criteria.is_empty() {
        out.push_str("done_criteria:\n");
        for criterion in &project.done_criteria {
            let _ = writeln!(out, "  - {}", quoted(criterion));
        }
    }
    if !project.team.is_empty() {
        out.push_str("team:\n");
        for member in &project.team {
            let _ = writeln!(out, "  - {}", quoted(member));
        }
    }
    if let Some(gate) = &project.integration_gate {
        let _ = writeln!(out, "integration_gate: {}", quoted(gate));
    }
    if let Some(base) = &project.base_branch {
        let _ = writeln!(out, "base_branch: {}", quoted(base));
    }
    out
}

/// An opened folder and the project name recorded when it was opened (none for a folder opened
/// by an older version, or a list written by hand).
pub type FolderEntry = (PathBuf, Option<String>);

fn parse_entries(location: &str, text: &str) -> Result<Vec<FolderEntry>, FactorySourceError> {
    let dto: FoldersFileDto = parse(location, text)?;
    if dto.schema != 1 {
        return Err(malformed(location, "unsupported schema (only 1 is known)"));
    }
    let mut folders: Vec<FolderEntry> = Vec::new();
    for entry in dto.folders {
        let (raw, name) = match entry {
            FolderEntryDto::Path(path) => (path, None),
            FolderEntryDto::Named(named) => (named.path, named.name),
        };
        let path = PathBuf::from(raw);
        if !path.is_absolute() {
            return Err(malformed(location, "every folder must be an absolute path"));
        }
        if name
            .as_deref()
            .is_some_and(|name| name.is_empty() || name.chars().count() > 64)
        {
            return Err(malformed(
                location,
                "a recorded name must have 1 to 64 characters",
            ));
        }
        if !folders.iter().any(|(known, _)| *known == path) {
            folders.push((path, name));
        }
    }
    Ok(folders)
}

fn render_entries(folders: &[FolderEntry]) -> String {
    let mut out = String::from("# The folders opened as projects on this machine.\nschema: 1\n");
    if folders.is_empty() {
        out.push_str("folders: []\n");
        return out;
    }
    out.push_str("folders:\n");
    for (folder, name) in folders {
        match name {
            None => {
                let _ = writeln!(out, "  - {}", quoted(&folder.to_string_lossy()));
            }
            Some(name) => {
                let _ = writeln!(out, "  - path: {}", quoted(&folder.to_string_lossy()));
                let _ = writeln!(out, "    name: {}", quoted(name));
            }
        }
    }
    out
}

/// The first symbolic link among `.fogon` and `.fogon/project.yaml` of `folder`, which a project
/// file is never read from or written through: a link could lead out of the folder.
fn project_link(folder: &Path) -> Option<&'static str> {
    let fogon = folder.join(".fogon");
    if std::fs::symlink_metadata(&fogon).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Some(".fogon is a symbolic link");
    }
    if std::fs::symlink_metadata(folder.join(PROJECT_FILE))
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Some(".fogon/project.yaml is a symbolic link");
    }
    None
}

/// The list of opened folders at `~/.fogon/folders.yaml` and the project file of each folder.
#[derive(Debug, Clone)]
pub struct DiskFolders {
    list: PathBuf,
    now_ms: i64,
}

impl DiskFolders {
    /// The list kept at `list`; `now_ms` stamps the backup of a rewrite.
    #[must_use]
    pub fn new(list: impl Into<PathBuf>, now_ms: i64) -> Self {
        Self {
            list: list.into(),
            now_ms,
        }
    }

    /// The list that sits next to `config` when that file lives in a `.fogon` folder
    /// (`~/.fogon/factory.yaml` and `~/.fogon/folders.yaml`); none for a `factory.yaml` anywhere
    /// else, which then has no opened folders.
    #[must_use]
    pub fn beside(config: &Path, now_ms: i64) -> Option<Self> {
        let dir = config.parent()?;
        (dir.file_name()? == ".fogon").then(|| Self::new(dir.join(LIST_FILE), now_ms))
    }

    /// The machine's list: `<home>/.fogon/folders.yaml`.
    #[must_use]
    pub fn of_home(home: &Path, now_ms: i64) -> Self {
        Self::new(home.join(".fogon").join(LIST_FILE), now_ms)
    }

    /// The path of the list.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.list
    }

    fn location(&self) -> String {
        self.list.display().to_string()
    }

    /// The opened folders with the name recorded for each, in list order.
    ///
    /// # Errors
    /// The list exists and cannot be read.
    pub fn entries(&self) -> Result<Vec<FolderEntry>, FactorySourceError> {
        let location = self.location();
        match std::fs::symlink_metadata(&self.list) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            _ => {}
        }
        let (text, _) =
            atomic::read_text(&self.list).map_err(|_| FactorySourceError::Unreadable {
                location: location.clone(),
                reason: "not a regular UTF-8 file within the size limit".to_owned(),
            })?;
        parse_entries(&location, &text)
    }

    /// Replaces the list, names included.
    ///
    /// # Errors
    /// The reason it could not be written; the list is as it was.
    pub fn save_entries(&self, folders: &[FolderEntry]) -> Result<(), String> {
        let rendered = render_entries(folders);
        let back = parse_entries(&self.location(), &rendered).map_err(|e| e.to_string())?;
        if back != folders {
            return Err("the list does not read back as written".to_owned());
        }
        let failed = |_: Failure| format!("cannot write {}", self.location());
        if let Some(parent) = self.list.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|_| format!("cannot write {}", self.location()))?;
        }
        match atomic::read_text(&self.list) {
            Ok((previous, permissions)) => {
                if previous == rendered {
                    return Ok(());
                }
                atomic::backup(&self.list, &previous, self.now_ms).map_err(failed)?;
                atomic::replace(&self.list, &rendered, Some(&permissions)).map_err(failed)
            }
            Err(_) if std::fs::symlink_metadata(&self.list).is_ok() => {
                Err(format!("cannot replace {}", self.location()))
            }
            Err(_) => atomic::replace(&self.list, &rendered, None).map_err(failed),
        }
    }
}

impl ProjectFolders for DiskFolders {
    fn opened(&self) -> Result<Vec<PathBuf>, FactorySourceError> {
        Ok(self.entries()?.into_iter().map(|(path, _)| path).collect())
    }

    fn save_opened(&self, folders: &[PathBuf]) -> Result<(), String> {
        // A folder that stays keeps the name recorded for it.
        let current = self.entries().map_err(|e| e.to_string())?;
        let entries: Vec<FolderEntry> = folders
            .iter()
            .map(|path| {
                let name = current
                    .iter()
                    .find(|(known, _)| known == path)
                    .and_then(|(_, name)| name.clone());
                (path.clone(), name)
            })
            .collect();
        self.save_entries(&entries)
    }

    fn recorded_name(&self, folder: &Path) -> Option<String> {
        self.entries()
            .ok()?
            .into_iter()
            .find(|(path, _)| path == folder)
            .and_then(|(_, name)| name)
    }

    fn record_name(&self, folder: &Path, name: &str) -> Result<(), String> {
        let mut entries = self.entries().map_err(|e| e.to_string())?;
        let entry = entries
            .iter_mut()
            .find(|(path, _)| path == folder)
            .ok_or("the folder is not in the list")?;
        entry.1 = Some(name.to_owned());
        self.save_entries(&entries)
    }

    fn read_project(&self, folder: &Path) -> FolderProject {
        if let Some(why) = project_link(folder) {
            return FolderProject::Invalid(why.to_owned());
        }
        let file = folder.join(PROJECT_FILE);
        let meta = match std::fs::symlink_metadata(&file) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return FolderProject::Missing;
            }
            Err(error) => {
                return FolderProject::Invalid(format!("cannot be read: {}", error.kind()));
            }
        };
        if !meta.is_file() {
            return FolderProject::Invalid("not a regular file".to_owned());
        }
        let Some(text) = atomic::read_checked(&file, &meta, MAX_FILE_BYTES as u64) else {
            return FolderProject::Invalid(
                "cannot be read: not UTF-8, or larger than the limit".to_owned(),
            );
        };
        match parse_project("", &text) {
            Ok(project) => FolderProject::Found(project),
            Err(FactorySourceError::Malformed {
                line,
                column,
                message,
                ..
            }) => FolderProject::Invalid(match (line, column) {
                (Some(line), Some(column)) => format!("{line}:{column}: {message}"),
                (Some(line), None) => format!("{line}: {message}"),
                _ => message,
            }),
            Err(other) => FolderProject::Invalid(other.to_string()),
        }
    }

    fn write_project(&self, folder: &Path, project: &ProjectDraft) -> Result<(), String> {
        if let Some(why) = project_link(folder) {
            return Err(why.to_owned());
        }
        let file = folder.join(PROJECT_FILE);
        let text = render_project(project);
        let back = parse_project("", &text).map_err(|e| e.to_string())?;
        if back != *project {
            return Err("the project does not read back as written".to_owned());
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.kind().to_string())?;
        }
        let mut handle = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
            .map_err(|e| e.kind().to_string())?;
        handle
            .write_all(text.as_bytes())
            .and_then(|()| handle.sync_all())
            .map_err(|e| e.kind().to_string())
    }
}

/// What the real disk says about a folder, as the [`FolderProbe`] port.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskProbe;

impl DiskProbe {
    fn git_text(path: &Path) -> Option<String> {
        let before = std::fs::symlink_metadata(path).ok()?;
        atomic::read_checked(path, &before, MAX_GIT_TEXT)
    }
}

impl FolderProbe for DiskProbe {
    fn canonical_dir(&self, raw: &str) -> Option<PathBuf> {
        let canonical = std::fs::canonicalize(raw)
            .ok()
            .filter(|canonical| canonical.as_os_str() == std::ffi::OsStr::new(raw))?;
        std::fs::symlink_metadata(&canonical)
            .is_ok_and(|meta| meta.file_type().is_dir())
            .then_some(canonical)
    }

    fn is_git_root(&self, folder: &Path) -> bool {
        std::fs::symlink_metadata(folder.join(".git")).is_ok_and(|meta| meta.file_type().is_dir())
    }

    fn git_config(&self, folder: &Path) -> Option<String> {
        Self::git_text(&folder.join(".git/config"))
    }

    fn origin_head(&self, folder: &Path) -> Option<String> {
        Self::git_text(&folder.join(".git/refs/remotes/origin/HEAD"))
    }
}

/// The real file system as the `Files` port of `init project`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskFiles;

impl Files for DiskFiles {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_symlink(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn create_dir_all(&self, path: &Path) -> Result<(), String> {
        std::fs::create_dir_all(path).map_err(|e| e.kind().to_string())
    }

    fn write_new(&self, path: &Path, content: &str) -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.kind().to_string())?;
        file.write_all(content.as_bytes())
            .map_err(|e| e.kind().to_string())
    }

    fn append(&self, path: &Path, content: &str) -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .map_err(|e| e.kind().to_string())?;
        file.write_all(content.as_bytes())
            .map_err(|e| e.kind().to_string())
    }
}
