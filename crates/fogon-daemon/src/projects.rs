//! Projects that live in a folder (D93, D94): `GET /v1/projects`, `POST /v1/setup/projects` and
//! `DELETE /v1/projects/{project}` (parts PJ1 and W6), and the one way the daemon takes a changed
//! set of projects into every part that read the factory ([`App::reload`]).
//!
//! The rules (a folder is the root of a git work tree inside `$HOME` with a GitHub `origin`, what
//! is created, which names are free) belong to `fogon-core`; this module only runs them against the
//! disk, one write at a time, and reloads.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fogon_core::factory::application::{
    AddFolderError, AddedFolder, FolderContext, FolderProject, LoadedFactory, OpenedProject,
    ProjectFolders, RemoveFolderError, RemovedFolder, add_project_folder,
    load_factory_with_folders, remove_project_folder,
};
use fogon_core::factory::domain::Factory;
use fogon_core::pass::domain::github_repo;
use fogon_core::work::domain::DEFAULT_WORKSPACE;
use serde_json::{Value, json};

use crate::app::{App, Params, failure, now_millis, setup_required};
use crate::engine::Engine;
use crate::pass::{Judged, PassSetup};
use crate::query;
use crate::swap::Swap;
use fogon_yaml::{DiskFiles, DiskFolders, DiskProbe, PROJECT_TEMPLATES, YamlFactoryFile};

/// What the daemon loaded: the factory with the projects of the opened folders merged in, and
/// where each folder project came from. `factory` is `None` in setup mode.
pub(crate) struct Loaded {
    pub(crate) factory: Option<Arc<Factory>>,
    pub(crate) opened: Vec<OpenedProject>,
    pub(crate) warnings: Vec<String>,
}

impl Loaded {
    pub(crate) fn new(loaded: Option<LoadedFactory>) -> Self {
        match loaded {
            Some(loaded) => Self {
                factory: Some(Arc::new(loaded.factory)),
                opened: loaded.opened,
                warnings: loaded.warnings,
            },
            None => Self {
                factory: None,
                opened: Vec::new(),
                warnings: Vec::new(),
            },
        }
    }
}

/// Why the factory could not be reloaded.
#[derive(Debug)]
pub(crate) struct ReloadError;

impl App {
    /// The factory as loaded now; `None` in setup mode.
    pub(crate) fn factory(&self) -> Option<Arc<Factory>> {
        self.loaded.get().factory.clone()
    }

    /// Loads `factory.yaml` and the opened folders again and puts the result in front of every
    /// reader: the factory itself, the chat roster, the pass's repositories and the
    /// routing's tables. Nothing changes when the load fails.
    ///
    /// Call it with `projects_lock` held, after changing the list of opened folders. The sync
    /// (part SY1) calls it too, after it created or archived projects. It reads files: run it on a
    /// blocking thread.
    pub(crate) fn reload(&self) -> Result<(), ReloadError> {
        let folders = DiskFolders::new(&self.folders, now_millis());
        let loaded = load_factory_with_folders(
            &YamlFactoryFile::new(&self.config),
            &folders,
            &crate::ProcessEnvironment,
        )
        .map_err(|_| ReloadError)?;
        let loaded = Loaded::new(Some(loaded));
        if let Some(factory) = &loaded.factory
            && let Some(engine) = &self.engine
        {
            engine.reload(factory);
        }
        self.loaded.set(Arc::new(loaded));
        Ok(())
    }

    /// Tells the open streams that the kitchen changed: the state the board shows now.
    pub(crate) async fn announce_kitchen(&self) {
        if let Some(engine) = &self.engine
            && let Ok(state) = engine.kitchen_state().await
        {
            self.events.append("kitchen.changed", &state);
        }
    }
}

/// Each project with the name of the agent its chat talks to (D105): the project's own agent,
/// which carries the project's name.
pub(crate) fn roster(factory: &Factory) -> Vec<(String, Option<String>)> {
    factory
        .projects()
        .iter()
        .map(|project| {
            let name = project.name.as_str().to_owned();
            (name.clone(), Some(name))
        })
        .collect()
}

/// What the pass needs of the factory: each project's repositories on GitHub as `owner/name`.
pub(crate) fn pass_setup(factory: &Factory) -> PassSetup {
    let repos = factory
        .projects()
        .iter()
        .map(|project| {
            let repos = project
                .repos
                .iter()
                .filter_map(|repo| github_repo(&repo.url))
                .collect();
            (project.name.as_str().to_owned(), repos)
        })
        .collect();
    let judged = factory
        .projects()
        .iter()
        .map(|project| {
            let judged = Judged {
                base: project.base_branch.clone(),
                done_criteria: project.done_criteria.clone(),
            };
            (project.name.as_str().to_owned(), judged)
        })
        .collect();
    PassSetup {
        repos: Swap::new(Arc::new(repos)),
        judged: Swap::new(Arc::new(judged)),
    }
}

/// The body of `GET /v1/kitchen`, in file order.
pub(crate) fn kitchen(factory: &Factory) -> Value {
    let orchestrator = factory.orchestrator();
    json!({
        "orchestrator": {
            "kind": orchestrator.mode().id(),
            "url": orchestrator.url(),
        },
        "projects": factory.projects().iter().map(|project| json!({
            "name": project.name.as_str(),
            "repos": project.repos.iter()
                .map(|repo| json!({"url": repo.url, "home": repo.home}))
                .collect::<Vec<_>>(),
            "agent_profile": project.agent_profile.as_str(),
        })).collect::<Vec<_>>(),
        "agent_profiles": factory.agent_profiles().iter().map(|profile| json!({
            "name": profile.name.as_str(),
            "provider": profile.provider.id(),
            "runtime": profile.runtime.as_str(),
            "model": profile.model,
            "effort": profile.effort.map(fogon_core::factory::domain::Level::id),
            "harness": profile.harness.id(),
        })).collect::<Vec<_>>(),
    })
}

// ---- the answers ------------------------------------------------------------------------------

/// Why a write was refused. The texts are ours: nothing of the folder's content is echoed.
enum Refusal {
    InvalidPath(&'static str),
    InvalidName(&'static str),
    Conflict(String),
    NotAllowed(&'static str),
    NotFound,
    /// The folder is fine but the factory cannot load with its project.
    NotLoadable,
    Internal(&'static str),
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Self::InvalidPath(why) => failure(StatusCode::BAD_REQUEST, "invalid_path", why),
            Self::InvalidName(why) => failure(StatusCode::BAD_REQUEST, "invalid_name", why),
            Self::Conflict(why) => failure(StatusCode::CONFLICT, "conflict", &why),
            Self::NotAllowed(why) => failure(StatusCode::CONFLICT, "not_allowed", why),
            Self::NotFound => failure(StatusCode::NOT_FOUND, "not_found", "no such project"),
            Self::NotLoadable => failure(
                StatusCode::CONFLICT,
                "refused",
                "the project cannot be loaded with this factory: fix its .fogon/project.yaml; \
                 the folder was not registered",
            ),
            Self::Internal(why) => failure(StatusCode::INTERNAL_SERVER_ERROR, "internal", why),
        }
    }
}

impl From<AddFolderError> for Refusal {
    fn from(error: AddFolderError) -> Self {
        match error {
            AddFolderError::InvalidPath(why) => Self::InvalidPath(why),
            AddFolderError::NotGitRoot => Self::InvalidPath("must be the root of a git work tree"),
            AddFolderError::NoGithubOrigin => {
                Self::InvalidPath("the folder has no 'origin' remote on github.com")
            }
            AddFolderError::NameRequired => {
                Self::InvalidName("a name is required: the folder has no .fogon/project.yaml")
            }
            AddFolderError::InvalidName(_) => Self::InvalidName(
                "must be 1 to 64 lowercase letters, digits and hyphens, starting with a letter",
            ),
            AddFolderError::NameMismatch { .. } => {
                Self::InvalidName("the name is not the one of the folder's .fogon/project.yaml")
            }
            AddFolderError::ProjectFile(_) => {
                Self::InvalidPath("the folder's .fogon/project.yaml is not valid")
            }
            AddFolderError::Conflict(why) => Self::Conflict(why),
            AddFolderError::Io(_) => Self::Internal("the folder could not be opened"),
        }
    }
}

fn invalid_body() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_body",
        "the body must be an object with a string 'path' and, optionally, a string 'name'",
    )
}

/// `{path, name?}` and nothing else.
fn parse_bring(body: &Bytes) -> Result<(String, Option<String>), Response> {
    let Ok(Value::Object(members)) = serde_json::from_slice::<Value>(body) else {
        return Err(invalid_body());
    };
    if members.keys().any(|key| key != "path" && key != "name") {
        return Err(invalid_body());
    }
    let Some(Value::String(path)) = members.get("path") else {
        return Err(invalid_body());
    };
    let name = match members.get("name") {
        None => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(_) => return Err(invalid_body()),
    };
    Ok((path.clone(), name))
}

/// The names `factory.yaml` itself lists: the loaded projects that no opened folder brought.
fn listed_names(loaded: &Loaded) -> Vec<String> {
    loaded.factory.as_ref().map_or_else(Vec::new, |factory| {
        factory
            .projects()
            .iter()
            .map(|project| project.name.as_str().to_owned())
            .filter(|name| !loaded.opened.iter().any(|opened| opened.name == *name))
            .collect()
    })
}

// ---- add --------------------------------------------------------------------------------------

impl App {
    /// Opens the folder and reloads; when the factory cannot load with the project, the list is
    /// put back as it was. Blocking.
    fn add_folder(&self, path: &str, name: Option<&str>) -> Result<AddedFolder, Refusal> {
        let folders = DiskFolders::new(&self.folders, now_millis());
        let before = folders
            .entries()
            .map_err(|_| Refusal::Internal("the list of opened folders cannot be read"))?;
        let names = listed_names(&self.loaded.get());
        let ctx = FolderContext {
            home: self.home.as_deref(),
            probe: &DiskProbe,
            files: &DiskFiles,
            folders: &folders,
            templates: &PROJECT_TEMPLATES,
        };
        let added = add_project_folder(&ctx, &names, path, name)?;
        if self.reload().is_err() {
            // The file the folder brought is what the factory refuses: do not keep the folder.
            let _ = folders.save_entries(&before);
            let _ = self.reload();
            return Err(Refusal::NotLoadable);
        }
        Ok(added)
    }

    /// Closes the folder of `name` and reloads; when the reload fails, the list is put back as it
    /// was (names included) and the memory is reloaded from it, so both stay equal. Blocking.
    fn remove_folder(&self, name: &str) -> Result<RemovedFolder, Refusal> {
        let folders = DiskFolders::new(&self.folders, now_millis());
        let before = folders
            .entries()
            .map_err(|_| Refusal::Internal("the list of opened folders cannot be read"))?;
        let names = listed_names(&self.loaded.get());
        let removed =
            remove_project_folder(&folders, &names, name).map_err(|error| match error {
                RemoveFolderError::Listed => Refusal::NotAllowed(
                    "the project is listed in factory.yaml: remove it from there",
                ),
                RemoveFolderError::Unknown => Refusal::NotFound,
                RemoveFolderError::Io => {
                    Refusal::Internal("the list of opened folders cannot be changed")
                }
            })?;
        if self.reload().is_err() {
            let _ = folders.save_entries(&before);
            let _ = self.reload();
            return Err(Refusal::Internal(
                "the factory could not be reloaded: the project was not removed",
            ));
        }
        Ok(removed)
    }
}

/// Runs `work` on a blocking thread.
async fn blocking<T: Send + 'static>(
    app: &Arc<App>,
    work: impl FnOnce(&App) -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || work(&app))
        .await
        .unwrap_or(Err(Refusal::Internal("the request could not be run")))
}

/// Whether the project is not on the orchestrator yet.
async fn sync_needed(engine: &Engine, name: &str) -> bool {
    engine
        .synced()
        .await
        .map_or(true, |synced| !synced.contains_key(name))
}

/// `POST /v1/setup/projects`.
pub(crate) async fn bring(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    let (path, name) = match parse_bring(&body) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    let _one_write = app.projects_lock.lock().await;
    let added = match blocking(&app, move |app| app.add_folder(&path, name.as_deref())).await {
        Ok(added) => added,
        Err(refusal) => return refusal.into_response(),
    };
    // The project is on the orchestrator before the answer says whether it still needs a sync.
    engine.apply_factory().await;
    app.announce_kitchen().await;
    Json(json!({
        "name": added.name,
        "path": added.path.display().to_string(),
        "created": added.created,
        "sync_needed": sync_needed(engine, &added.name).await,
    }))
    .into_response()
}

/// `DELETE /v1/projects/{project}`.
pub(crate) async fn remove(State(app): State<Arc<App>>, Path(project): Path<String>) -> Response {
    if app.engine.is_none() {
        return setup_required();
    }
    let _one_write = app.projects_lock.lock().await;
    let removed = match blocking(&app, move |app| app.remove_folder(&project)).await {
        Ok(removed) => removed,
        Err(refusal) => return refusal.into_response(),
    };
    app.announce_kitchen().await;
    Json(json!({"name": removed.name, "sync_needed": true})).into_response()
}

// ---- list -------------------------------------------------------------------------------------

struct Entry {
    name: String,
    path: Option<PathBuf>,
    repos: Vec<(String, bool)>,
    base_branch: String,
}

impl Entry {
    fn json(&self, workspace: &str, synced: bool, chat: bool) -> Value {
        json!({
            "name": self.name,
            "workspace": workspace,
            "path": self.path.as_ref().map(|path| path.display().to_string()),
            "source": if self.path.is_some() { "folder" } else { "factory" },
            "repos": self.repos.iter()
                .map(|(url, home)| json!({"url": url, "home": home}))
                .collect::<Vec<_>>(),
            "base_branch": self.base_branch,
            "synced": synced,
            "chat": chat,
        })
    }
}

/// The projects of the loaded factory, `factory.yaml`'s first and then the folders', as they came.
fn entries_of(loaded: &Loaded, factory: &Factory) -> Vec<Entry> {
    factory
        .projects()
        .iter()
        .map(|project| Entry {
            name: project.name.as_str().to_owned(),
            path: loaded
                .opened
                .iter()
                .find(|opened| opened.name == project.name.as_str())
                .map(|opened| opened.path.clone()),
            repos: project
                .repos
                .iter()
                .map(|repo| (repo.url.clone(), repo.home))
                .collect(),
            base_branch: project.base_branch.clone(),
        })
        .collect()
}

/// Without a factory: the opened folders' project files as they are (nothing is validated).
fn entries_of_folders(folders: &DiskFolders) -> Result<(Vec<Entry>, Vec<String>), Refusal> {
    let list = folders
        .opened()
        .map_err(|_| Refusal::Internal("the list of opened folders cannot be read"))?;
    let (mut entries, mut warnings) = (Vec::new(), Vec::new());
    for folder in list {
        match folders.read_project(&folder) {
            FolderProject::Found(project) => entries.push(Entry {
                name: project.name,
                path: Some(folder),
                repos: project
                    .repos
                    .into_iter()
                    .map(|repo| (repo.url, repo.home == Some(true)))
                    .collect(),
                base_branch: project.base_branch.unwrap_or_else(|| "develop".to_owned()),
            }),
            FolderProject::Missing => warnings.push(format!(
                "{} is open but has no .fogon/project.yaml: skipped",
                folder.display()
            )),
            FolderProject::Invalid(_) => warnings.push(format!(
                "{} has a .fogon/project.yaml that is not valid: skipped",
                folder.display()
            )),
        }
    }
    Ok((entries, warnings))
}

/// The entries, the warnings and the names of the projects the orchestrator has.
type Listing = (Vec<Entry>, Vec<String>, HashMap<String, String>);

async fn listing(app: &Arc<App>, loaded: &Loaded) -> Result<Listing, Response> {
    let internal = |why| failure(StatusCode::INTERNAL_SERVER_ERROR, "internal", why);
    if let (Some(factory), Some(engine)) = (&loaded.factory, &app.engine) {
        let synced = engine
            .synced()
            .await
            .map_err(|_| internal("the state could not be read"))?;
        return Ok((entries_of(loaded, factory), loaded.warnings.clone(), synced));
    }
    // Setup mode: only the opened folders, and nothing is synced.
    let folders = DiskFolders::new(&app.folders, now_millis());
    let read = tokio::task::spawn_blocking(move || entries_of_folders(&folders))
        .await
        .map_err(|_| internal("the list of opened folders could not be read"))?
        .map_err(IntoResponse::into_response)?;
    Ok((read.0, read.1, HashMap::new()))
}

/// The workspace of a project: the one the orchestrator holds it in, `default` when it has not
/// been synced yet (D140).
fn workspace_of<'a>(synced: &'a HashMap<String, String>, name: &str) -> &'a str {
    synced.get(name).map_or(DEFAULT_WORKSPACE, String::as_str)
}

/// `GET /v1/projects`, of one workspace when `workspace` is given.
pub(crate) async fn list(State(app): State<Arc<App>>, params: Params) -> Response {
    let filter = match params {
        Ok(Query(pairs)) => query::workspace(&pairs),
        Err(_) => Err("the query is not valid"),
    };
    let filter = match filter {
        Ok(filter) => filter,
        Err(message) => return failure(StatusCode::BAD_REQUEST, "invalid_query", message),
    };
    let loaded = app.loaded.get();
    let (entries, warnings, synced) = match listing(&app, &loaded).await {
        Ok(listing) => listing,
        Err(response) => return response,
    };
    let mut projects = Vec::new();
    for entry in &entries {
        let workspace = workspace_of(&synced, &entry.name);
        if filter.as_deref().is_some_and(|wanted| wanted != workspace) {
            continue;
        }
        let is_synced = synced.contains_key(&entry.name);
        let chat = match &app.engine {
            Some(engine) if is_synced => engine.chat().can_open(&entry.name).await.unwrap_or(false),
            _ => false,
        };
        projects.push(entry.json(workspace, is_synced, chat));
    }
    Json(json!({"projects": projects, "warnings": warnings})).into_response()
}
