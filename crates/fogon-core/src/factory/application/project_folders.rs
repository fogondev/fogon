//! Projects that live in a folder (D93, D94): the machine's list of opened folders, the loader
//! that merges them with the projects `factory.yaml` still lists, and the use cases that open
//! and close a folder. Reading and writing files belongs to the adapters.

use std::path::{Path, PathBuf};

use super::init_project::{
    FileAction, Files, InitProjectError, ProjectTemplates, apply_init_project, plan_init_project,
};
use super::load::{ConfigIssue, LoadFactoryError, validate};
use super::ports::{Environment, FactorySource, FactorySourceError};
use crate::factory::domain::{Factory, ProjectDraft, RepoDraft};
use crate::shared::domain::{
    Name, check_repo_url, origin_url, quote, ssh_to_https, strip_remote_url, valid_branch,
};

/// Where a folder keeps its project, relative to the folder.
pub const PROJECT_FILE: &str = ".fogon/project.yaml";

/// What reading the project of an opened folder found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderProject {
    /// The folder, or its `.fogon/project.yaml`, is not there.
    Missing,
    /// The file is there and is not a valid project file: what is wrong, without a value from it.
    Invalid(String),
    /// The project, not yet validated against the factory.
    Found(ProjectDraft),
}

/// Port to the machine's list of opened folders (`~/.fogon/folders.yaml`) and to the project file
/// of each folder.
pub trait ProjectFolders {
    /// The opened folders, in the order they were opened. Empty when there is no list yet.
    ///
    /// # Errors
    /// The list exists and cannot be read.
    fn opened(&self) -> Result<Vec<PathBuf>, FactorySourceError>;

    /// Replaces the list.
    ///
    /// # Errors
    /// The reason it could not be written; the list is as it was.
    fn save_opened(&self, folders: &[PathBuf]) -> Result<(), String>;

    /// The project name recorded for `folder` when it was opened, if one was: the only way to name
    /// a folder that is gone.
    fn recorded_name(&self, folder: &Path) -> Option<String>;

    /// Records `name` for `folder`, which must be in the list.
    ///
    /// # Errors
    /// The reason it could not be written; the list is as it was.
    fn record_name(&self, folder: &Path, name: &str) -> Result<(), String>;

    /// The project file of `folder`. A project file that is, or sits behind, a symbolic link is
    /// [`FolderProject::Invalid`]: nothing is read or written through a link.
    fn read_project(&self, folder: &Path) -> FolderProject;

    /// Writes the project file of `folder`, which must not have one.
    ///
    /// # Errors
    /// The reason it could not be written.
    fn write_project(&self, folder: &Path, project: &ProjectDraft) -> Result<(), String>;
}

/// A project that came from an opened folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedProject {
    /// The project's name.
    pub name: String,
    /// The folder.
    pub path: PathBuf,
}

/// The factory with the projects of the opened folders merged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFactory {
    /// The validated configuration.
    pub factory: Factory,
    /// The folder projects, in list order.
    pub opened: Vec<OpenedProject>,
    /// Folders that were skipped because they are gone, one line each.
    pub warnings: Vec<String>,
}

fn project_file_of(folder: &Path) -> String {
    folder.join(PROJECT_FILE).display().to_string()
}

/// Loads `source` and adds the project of every opened folder: `projects[]` of `factory.yaml`,
/// then one per folder in list order. The rules are the ones of a listed project.
///
/// A folder that is gone, or has no project file, is skipped with a warning; a project file that
/// is not valid, or a name used twice, is an error that names the file.
///
/// # Errors
/// [`LoadFactoryError::Source`] when the factory or the list cannot be read,
/// [`LoadFactoryError::Invalid`] with every problem otherwise.
pub fn load_factory_with_folders(
    source: &dyn FactorySource,
    folders: &dyn ProjectFolders,
    env: &dyn Environment,
) -> Result<LoadedFactory, LoadFactoryError> {
    let mut draft = source.load()?;
    let listed = draft.projects.len();
    let list = folders.opened()?;
    let mut issues = Vec::new();
    let mut warnings = Vec::new();
    if let Some(warning) = legacy_warning(&draft) {
        warnings.push(warning);
    }
    let mut opened: Vec<OpenedProject> = Vec::new();
    // The file that defined each name, for the error of a repeat.
    let mut origins: Vec<(String, String)> = draft
        .projects
        .iter()
        .map(|project| (project.name.clone(), "factory.yaml".to_owned()))
        .collect();
    let mut added: Vec<(PathBuf, ProjectDraft)> = Vec::new();
    for folder in list {
        let file = project_file_of(&folder);
        match folders.read_project(&folder) {
            FolderProject::Missing => warnings.push(format!(
                "{} is open but has no {PROJECT_FILE}: skipped",
                folder.display()
            )),
            FolderProject::Invalid(why) => issues.push(ConfigIssue {
                path: file,
                message: why,
            }),
            FolderProject::Found(mut project) => {
                keep_opened_name(folders, &folder, &file, &mut project, &mut warnings);
                if let Some((_, first)) = origins.iter().find(|(name, _)| *name == project.name) {
                    issues.push(ConfigIssue {
                        path: "projects".to_owned(),
                        message: format!(
                            "project name {} is defined by {first} and by {file}",
                            quote(&project.name)
                        ),
                    });
                    continue;
                }
                origins.push((project.name.clone(), file));
                added.push((folder, project));
            }
        }
    }
    for (folder, project) in &added {
        opened.push(OpenedProject {
            name: project.name.clone(),
            path: folder.clone(),
        });
        draft.projects.push(project.clone());
    }
    let issues_so_far = issues;
    match validate(draft, env) {
        Ok(mut factory) if issues_so_far.is_empty() => {
            factory.mark_folder_projects(
                opened
                    .iter()
                    .filter_map(|project| project.name.parse::<Name>().ok())
                    .collect(),
            );
            Ok(LoadedFactory {
                factory,
                opened,
                warnings,
            })
        }
        Ok(_) => Err(LoadFactoryError::Invalid(issues_so_far)),
        Err(found) => {
            let mut all = remap(found, listed, &added);
            let mut merged = issues_so_far;
            merged.append(&mut all);
            Err(LoadFactoryError::Invalid(merged))
        }
    }
}

/// The orchestrator owns the name once `fogon project add` seeded it (D151): a later edit of the
/// file warns and never renames the project.
fn keep_opened_name(
    folders: &dyn ProjectFolders,
    folder: &Path,
    file: &str,
    project: &mut ProjectDraft,
    warnings: &mut Vec<String>,
) {
    if let Some(recorded) = folders.recorded_name(folder)
        && recorded != project.name
    {
        warnings.push(format!(
            "{file} names the project {}, but it was opened as {}: the orchestrator's name wins: rename it there with `fogon apply` if you mean to",
            quote(&project.name),
            quote(&recorded)
        ));
        project.name = recorded;
    }
}

/// The one line that says `factory.yaml` still defines what the orchestrator owns (D151).
fn legacy_warning(draft: &crate::factory::domain::FactoryDraft) -> Option<String> {
    let legacy: Vec<&str> = [
        (!draft.projects.is_empty()).then_some("projects"),
        (!draft.agent_profiles.is_empty()).then_some("agent_profiles"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!legacy.is_empty()).then(|| {
        format!(
            "factory.yaml still defines {}: they are definitions of the orchestrator now (D151); they are read for now. Run `fogon export` to save them as a file `fogon apply` takes, then remove them from factory.yaml",
            legacy.join(" and ")
        )
    })
}

/// An issue found under `projects[i]` of a folder project, pointing at its file instead.
fn remap(
    issues: Vec<ConfigIssue>,
    listed: usize,
    added: &[(PathBuf, ProjectDraft)],
) -> Vec<ConfigIssue> {
    issues
        .into_iter()
        .map(|issue| {
            let located = issue
                .path
                .strip_prefix("projects[")
                .and_then(|rest| rest.split_once(']'))
                .and_then(|(index, rest)| Some((index.parse::<usize>().ok()?, rest)))
                .and_then(|(index, rest)| {
                    let (folder, _) = added.get(index.checked_sub(listed)?)?;
                    Some((folder, rest.trim_start_matches('.')))
                });
            match located {
                Some((folder, "")) => ConfigIssue {
                    path: project_file_of(folder),
                    message: issue.message,
                },
                Some((folder, rest)) => ConfigIssue {
                    path: project_file_of(folder),
                    message: format!("{rest}: {}", issue.message),
                },
                None => issue,
            }
        })
        .collect()
}

// ---- opening and closing a folder -----------------------------------------------------------

/// What the checks of a folder read from the disk. Adapters never follow a link out of the folder
/// and read only what is asked.
pub trait FolderProbe {
    /// `raw` as a path when it is an existing folder whose real path is `raw` itself (absolute,
    /// no `.`, `..`, `//`, trailing `/` or link at any level).
    fn canonical_dir(&self, raw: &str) -> Option<PathBuf>;
    /// Whether `folder/.git` is a directory (the root of a work tree, not a linked one).
    fn is_git_root(&self, folder: &Path) -> bool;
    /// The text of `.git/config`, when it is a small regular file.
    fn git_config(&self, folder: &Path) -> Option<String>;
    /// The text of `.git/refs/remotes/origin/HEAD`, when there is one.
    fn origin_head(&self, folder: &Path) -> Option<String>;
}

/// Everything opening a folder works with.
pub struct FolderContext<'a> {
    /// The user's home: a folder must be strictly inside it. Without one nothing is accepted.
    pub home: Option<&'a Path>,
    /// What the disk says about the folder.
    pub probe: &'a dyn FolderProbe,
    /// The files `fogon init project` creates.
    pub files: &'a dyn Files,
    /// The list of folders and their project files.
    pub folders: &'a dyn ProjectFolders,
    /// The content of the files `fogon init project` creates.
    pub templates: &'a ProjectTemplates<'a>,
}

/// A folder that is now open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddedFolder {
    /// The project's name.
    pub name: String,
    /// The folder.
    pub path: PathBuf,
    /// What was created, relative to the folder.
    pub created: Vec<String>,
}

/// Why a folder was not opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AddFolderError {
    /// The path is not an acceptable folder.
    #[error("{0}")]
    InvalidPath(&'static str),
    /// The folder is not the root of a git work tree.
    #[error("the folder is not the root of a git work tree")]
    NotGitRoot,
    /// The folder has no `origin` on GitHub.
    #[error("the folder has no 'origin' remote on github.com")]
    NoGithubOrigin,
    /// The folder has no project file and no name was given.
    #[error("the folder has no {PROJECT_FILE}: a name is required")]
    NameRequired,
    /// The name is not a valid project name.
    #[error("invalid project name: {0}")]
    InvalidName(String),
    /// The given name is not the one of the project file.
    #[error("the folder's {PROJECT_FILE} names the project {file}, not {given}")]
    NameMismatch {
        /// The name that was given, quoted.
        given: String,
        /// The name in the file, quoted.
        file: String,
    },
    /// The project file cannot be used.
    #[error("{PROJECT_FILE}: {0}")]
    ProjectFile(String),
    /// The name or the folder is taken.
    #[error("{0}")]
    Conflict(String),
    /// Something could not be read or written.
    #[error("{0}")]
    Io(String),
}

/// Opens `raw` as a project folder.
///
/// The folder must be canonical, strictly inside the home, the root of a git work tree and have a
/// GitHub `origin`. With a `.fogon/project.yaml` the folder is only registered (the name comes
/// from the file; a given `name` must equal it). Without one, the `.fogon/` skeleton of `fogon init
/// project` and then the project file are created (`name` is required; the `origin` is the home
/// repo; the base branch is the origin's default branch, else `develop`) and the folder is
/// registered. Nothing is written before every check passes.
///
/// `factory_names` are the projects `factory.yaml` lists.
///
/// # Errors
/// [`AddFolderError`], one per rule.
pub fn add_project_folder(
    ctx: &FolderContext<'_>,
    factory_names: &[String],
    raw: &str,
    name: Option<&str>,
) -> Result<AddedFolder, AddFolderError> {
    let path = checked_folder(ctx, raw)?;
    let origin = github_origin(ctx.probe, &path)?;
    let mut list = ctx
        .folders
        .opened()
        .map_err(|e| AddFolderError::Io(e.to_string()))?;
    if list.contains(&path) {
        return Err(AddFolderError::Conflict(
            "the folder is already open".to_owned(),
        ));
    }
    let taken = taken_names(ctx.folders, &list, factory_names);
    let existing = ctx.folders.read_project(&path);
    let (name, created) = match existing {
        FolderProject::Invalid(why) => return Err(AddFolderError::ProjectFile(why)),
        FolderProject::Found(project) => {
            if let Some(given) = name.filter(|given| *given != project.name) {
                return Err(AddFolderError::NameMismatch {
                    given: quote(given),
                    file: quote(&project.name),
                });
            }
            check_name_free(&taken, &project.name)?;
            (project.name, Vec::new())
        }
        FolderProject::Missing => {
            let name = name.ok_or(AddFolderError::NameRequired)?;
            name.parse::<Name>()
                .map_err(|error| AddFolderError::InvalidName(error.to_string()))?;
            check_name_free(&taken, name)?;
            let created = create_project(ctx, &path, name, &origin)?;
            (name.to_owned(), created)
        }
    };
    let before = list.clone();
    list.push(path.clone());
    ctx.folders.save_opened(&list).map_err(AddFolderError::Io)?;
    if let Err(why) = ctx.folders.record_name(&path, &name) {
        let _ = ctx.folders.save_opened(&before);
        return Err(AddFolderError::Io(why));
    }
    Ok(AddedFolder {
        name,
        path,
        created,
    })
}

fn checked_folder(ctx: &FolderContext<'_>, raw: &str) -> Result<PathBuf, AddFolderError> {
    if raw.is_empty() || raw.chars().count() > 1024 || raw.contains('\0') {
        return Err(AddFolderError::InvalidPath(
            "must have 1 to 1024 characters",
        ));
    }
    let path = ctx
        .probe
        .canonical_dir(raw)
        .ok_or(AddFolderError::InvalidPath(
            "must be an existing folder, absolute and canonical",
        ))?;
    if !ctx
        .home
        .is_some_and(|home| path != home && path.starts_with(home))
    {
        return Err(AddFolderError::InvalidPath(
            "must be inside your home folder",
        ));
    }
    if !ctx.probe.is_git_root(&path) {
        return Err(AddFolderError::NotGitRoot);
    }
    Ok(path)
}

/// The `https` URL of the folder's `origin`, when it is a repository on github.com.
fn github_origin(probe: &dyn FolderProbe, folder: &Path) -> Result<String, AddFolderError> {
    let url = probe
        .git_config(folder)
        .as_deref()
        .and_then(origin_url)
        .as_deref()
        .and_then(strip_remote_url)
        .ok_or(AddFolderError::NoGithubOrigin)?;
    // Only the URL is checked here: the repository's name need not be a project name (a dot,
    // as in `fogon.dev`), since the name comes from the project file or the request.
    let url = ssh_to_https(url.trim()).unwrap_or_else(|| url.trim().to_owned());
    check_repo_url(&url).map_err(|_| AddFolderError::NoGithubOrigin)?;
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .unwrap_or("");
    if host.eq_ignore_ascii_case("github.com") {
        Ok(url)
    } else {
        Err(AddFolderError::NoGithubOrigin)
    }
}

/// The default branch of the origin, as `refs/remotes/origin/HEAD` says, else `develop`.
fn base_branch(probe: &dyn FolderProbe, folder: &Path) -> String {
    probe
        .origin_head(folder)
        .and_then(|text| {
            let target = text.trim().strip_prefix("ref:")?.trim();
            target
                .strip_prefix("refs/remotes/origin/")
                .map(str::to_owned)
        })
        .filter(|branch| valid_branch(branch))
        .unwrap_or_else(|| "develop".to_owned())
}

/// Every project name in use: the listed ones and the ones of the opened folders.
fn taken_names(folders: &dyn ProjectFolders, list: &[PathBuf], listed: &[String]) -> Vec<String> {
    let mut names = listed.to_vec();
    for folder in list {
        match folders.read_project(folder) {
            FolderProject::Found(project) => names.push(project.name),
            // A folder that is gone still holds the name it was opened with.
            FolderProject::Missing => names.extend(folders.recorded_name(folder)),
            FolderProject::Invalid(_) => {}
        }
    }
    names
}

fn check_name_free(taken: &[String], name: &str) -> Result<(), AddFolderError> {
    if taken.iter().any(|taken| taken == name) {
        return Err(AddFolderError::Conflict(format!(
            "another project is already named {}",
            quote(name)
        )));
    }
    Ok(())
}

/// Creates the skeleton and the project file; the paths created.
fn create_project(
    ctx: &FolderContext<'_>,
    folder: &Path,
    name: &str,
    origin: &str,
) -> Result<Vec<String>, AddFolderError> {
    let plan = plan_init_project(ctx.files, folder, ctx.templates)
        .map_err(|error| AddFolderError::Io(error.to_string()))?;
    let mut created: Vec<String> = plan
        .files
        .iter()
        .filter(|file| matches!(file.action, FileAction::Create(_)))
        .map(|file| file.path.display().to_string())
        .collect();
    apply_init_project(ctx.files, &plan)
        .map_err(|error: InitProjectError| AddFolderError::Io(error.to_string()))?;
    let project = ProjectDraft {
        name: name.to_owned(),
        repos: vec![RepoDraft {
            url: origin.to_owned(),
            home: Some(true),
        }],
        agent_profile: None,
        done_criteria: Vec::new(),
        base_branch: Some(base_branch(ctx.probe, folder)),
        key_prefix: None,
    };
    ctx.folders
        .write_project(folder, &project)
        .map_err(AddFolderError::Io)?;
    created.push(PROJECT_FILE.to_owned());
    Ok(created)
}

/// A folder that is no longer open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedFolder {
    /// The project's name.
    pub name: String,
    /// The folder, which is left as it is.
    pub path: PathBuf,
}

/// Why a project was not removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RemoveFolderError {
    /// `factory.yaml` lists it: remove it there.
    #[error("the project is listed in factory.yaml: remove it from there")]
    Listed,
    /// No such project.
    #[error("no such project")]
    Unknown,
    /// The list could not be read or written.
    #[error("the list of opened folders cannot be changed")]
    Io,
}

/// Takes the project `name` off the list of opened folders, also when its folder is gone. The folder
/// and its `.fogon/` are never touched; the next sync archives the project in the orchestrator.
///
/// # Errors
/// [`RemoveFolderError`], one per rule.
pub fn remove_project_folder(
    folders: &dyn ProjectFolders,
    factory_names: &[String],
    name: &str,
) -> Result<RemovedFolder, RemoveFolderError> {
    let list = folders.opened().map_err(|_| RemoveFolderError::Io)?;
    let found = list
        .iter()
        .position(|folder| match folders.read_project(folder) {
            FolderProject::Found(project) => project.name == name,
            // A folder that is gone is named by what was recorded when it was opened.
            FolderProject::Missing => folders.recorded_name(folder).as_deref() == Some(name),
            FolderProject::Invalid(_) => false,
        });
    let Some(index) = found else {
        return Err(if factory_names.iter().any(|listed| listed == name) {
            RemoveFolderError::Listed
        } else {
            RemoveFolderError::Unknown
        });
    };
    let mut rest = list.clone();
    let path = rest.remove(index);
    folders
        .save_opened(&rest)
        .map_err(|_| RemoveFolderError::Io)?;
    Ok(RemovedFolder {
        name: name.to_owned(),
        path,
    })
}
