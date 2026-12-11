//! The loader that merges `factory.yaml` with the projects of the opened folders, and the use
//! cases that open and close a folder, through their ports with fakes (D93, D94).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
#![allow(clippy::assert_is_empty)] // `is_empty` reads better than a typed empty array

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::*;
use crate::factory::domain::{
    AgentDraft, FactoryDraft, HumanDraft, OrchestratorDraft, ProjectDraft, RepoDraft, RuntimeDraft,
};

struct Source(FactoryDraft);

impl FactorySource for Source {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

struct Env;

impl Environment for Env {
    fn var(&self, name: &str) -> Option<String> {
        Some(format!("value-of-{name}"))
    }
}

fn agent(name: &str, role: &str) -> AgentDraft {
    AgentDraft {
        name: name.into(),
        role: role.into(),
        provider: "claude-code".into(),
        runtime: "local".into(),
        ..AgentDraft::default()
    }
}

fn project(name: &str, url: &str, team: &[&str]) -> ProjectDraft {
    ProjectDraft {
        name: name.into(),
        repos: vec![RepoDraft {
            url: url.into(),
            home: Some(true),
        }],
        agent_profile: None,
        done_criteria: Vec::new(),
        team: team.iter().map(|t| (*t).to_owned()).collect(),
        integration_gate: None,
        base_branch: None,
    }
}

/// A factory with the three agents a CI-gated project needs and one listed project.
fn factory_draft() -> FactoryDraft {
    FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".into(),
            url: "${MULTICA_URL}".into(),
            token: Some("${MULTICA_API_TOKEN}".into()),
            workspace: "${MULTICA_WORKSPACE}".into(),
        },
        providers: vec!["claude-code".into()],
        runtimes: vec![RuntimeDraft {
            name: "local".into(),
            kind: Some("host".into()),
            machine: None,
        }],
        agents: vec![
            agent("architect", "architect"),
            agent("dev", "developer"),
            agent("gate", "ci-gate"),
        ],
        projects: vec![project(
            "listed",
            "https://github.com/acme/listed",
            &["architect", "dev", "gate"],
        )],
        human: Some(HumanDraft {
            language: Some("en".into()),
        }),
        ..FactoryDraft::default()
    }
}

/// The machine's list of folders and what each one holds, in memory.
#[derive(Default)]
struct FakeFolders {
    opened: RefCell<Vec<PathBuf>>,
    projects: RefCell<BTreeMap<PathBuf, FolderProject>>,
    saves: RefCell<usize>,
    names: RefCell<BTreeMap<PathBuf, String>>,
}

impl FakeFolders {
    fn with(entries: &[(&str, FolderProject)]) -> Self {
        let fake = Self::default();
        for (path, found) in entries {
            fake.opened.borrow_mut().push(PathBuf::from(path));
            fake.projects
                .borrow_mut()
                .insert(PathBuf::from(path), found.clone());
        }
        fake
    }
}

impl ProjectFolders for FakeFolders {
    fn opened(&self) -> Result<Vec<PathBuf>, FactorySourceError> {
        Ok(self.opened.borrow().clone())
    }
    fn save_opened(&self, folders: &[PathBuf]) -> Result<(), String> {
        *self.opened.borrow_mut() = folders.to_vec();
        *self.saves.borrow_mut() += 1;
        Ok(())
    }
    fn recorded_name(&self, folder: &Path) -> Option<String> {
        self.names.borrow().get(folder).cloned()
    }
    fn record_name(&self, folder: &Path, name: &str) -> Result<(), String> {
        self.names
            .borrow_mut()
            .insert(folder.to_path_buf(), name.to_owned());
        Ok(())
    }
    fn read_project(&self, folder: &Path) -> FolderProject {
        self.projects
            .borrow()
            .get(folder)
            .cloned()
            .unwrap_or(FolderProject::Missing)
    }
    fn write_project(&self, folder: &Path, draft: &ProjectDraft) -> Result<(), String> {
        self.projects
            .borrow_mut()
            .insert(folder.to_path_buf(), FolderProject::Found(draft.clone()));
        Ok(())
    }
}

fn found(name: &str, url: &str) -> FolderProject {
    FolderProject::Found(project(name, url, &[]))
}

fn load(draft: FactoryDraft, folders: &FakeFolders) -> Result<LoadedFactory, LoadFactoryError> {
    load_factory_with_folders(&Source(draft), folders, &Env)
}

fn issues(draft: FactoryDraft, folders: &FakeFolders) -> Vec<String> {
    match load(draft, folders) {
        Err(LoadFactoryError::Invalid(issues)) => issues.iter().map(ToString::to_string).collect(),
        other => panic!("expected issues, got {other:?}"),
    }
}

#[test]
fn a_factory_without_folders_loads_exactly_as_before() {
    let folders = FakeFolders::default();
    let loaded = load(factory_draft(), &folders).unwrap();
    let plain = load_factory(&Source(factory_draft()), &Env).unwrap();
    assert_eq!(loaded.factory, plain);
    assert!(loaded.warnings.is_empty());
    assert!(loaded.opened.is_empty());
}

#[test]
fn the_projects_are_the_listed_ones_then_one_per_opened_folder() {
    let folders = FakeFolders::with(&[
        (
            "/home/a/zeta",
            found("zeta", "https://github.com/acme/zeta"),
        ),
        (
            "/home/a/alpha",
            found("alpha", "https://github.com/acme/alpha"),
        ),
    ]);
    let loaded = load(factory_draft(), &folders).unwrap();
    let names: Vec<&str> = loaded
        .factory
        .projects()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["listed", "zeta", "alpha"]);
    assert_eq!(
        loaded.opened,
        [
            OpenedProject {
                name: "zeta".into(),
                path: PathBuf::from("/home/a/zeta")
            },
            OpenedProject {
                name: "alpha".into(),
                path: PathBuf::from("/home/a/alpha")
            },
        ]
    );
}

#[test]
fn a_folder_project_without_a_team_gets_the_whole_brigade() {
    let folders = FakeFolders::with(&[("/home/a/p", found("p", "https://github.com/acme/p"))]);
    let loaded = load(factory_draft(), &folders).unwrap();
    let project = &loaded.factory.projects()[1];
    let team: Vec<&str> = project
        .team
        .iter()
        .map(crate::shared::domain::Name::as_str)
        .collect();
    assert_eq!(team, ["architect", "dev", "gate"]);
}

#[test]
fn a_name_in_the_factory_and_in_a_folder_is_an_error_naming_both_sources() {
    let folders = FakeFolders::with(&[(
        "/home/a/dup",
        found("listed", "https://github.com/acme/dup"),
    )]);
    let found = issues(factory_draft(), &folders);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("\"listed\""), "{found:?}");
    assert!(found[0].contains("factory.yaml"), "{found:?}");
    assert!(
        found[0].contains("/home/a/dup/.fogon/project.yaml"),
        "{found:?}"
    );
}

#[test]
fn two_folders_with_the_same_name_name_both_files() {
    let folders = FakeFolders::with(&[
        ("/home/a/one", found("same", "https://github.com/acme/one")),
        ("/home/a/two", found("same", "https://github.com/acme/two")),
    ]);
    let found = issues(factory_draft(), &folders);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("/home/a/one/.fogon/project.yaml"));
    assert!(found[0].contains("/home/a/two/.fogon/project.yaml"));
}

#[test]
fn a_folder_that_is_gone_is_skipped_with_a_warning() {
    let folders = FakeFolders::with(&[
        ("/home/a/gone", FolderProject::Missing),
        (
            "/home/a/here",
            found("here", "https://github.com/acme/here"),
        ),
    ]);
    let loaded = load(factory_draft(), &folders).unwrap();
    assert_eq!(loaded.factory.projects().len(), 2);
    assert_eq!(loaded.warnings.len(), 1);
    assert!(loaded.warnings[0].contains("/home/a/gone"));
    assert_eq!(loaded.opened.len(), 1);
}

#[test]
fn an_invalid_project_file_is_a_load_error_that_names_the_folder() {
    let folders = FakeFolders::with(&[(
        "/home/a/bad",
        FolderProject::Invalid("unknown field \"nope\"".into()),
    )]);
    let found = issues(factory_draft(), &folders);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("/home/a/bad/.fogon/project.yaml"));
    assert!(found[0].contains("unknown field"));
}

#[test]
fn the_problems_of_a_folder_project_point_at_its_file_not_at_an_index() {
    let mut bad = project("bad", "ssh://not-allowed/x", &[]);
    bad.integration_gate = Some("nope".into());
    let folders = FakeFolders::with(&[("/home/a/bad", FolderProject::Found(bad))]);
    let found = issues(factory_draft(), &folders);
    assert!(!found.is_empty());
    for line in &found {
        assert!(
            line.starts_with("/home/a/bad/.fogon/project.yaml"),
            "{line}"
        );
        assert!(!line.contains("projects["), "{line}");
    }
}

// ---- add_project_folder -------------------------------------------------------------------

#[derive(Default)]
struct FakeProbe {
    /// Canonical folders that exist, with their `.git/config` and `origin/HEAD` text.
    folders: BTreeMap<String, (bool, Option<String>, Option<String>)>,
}

impl FakeProbe {
    fn repo(mut self, path: &str, config: Option<&str>, head: Option<&str>) -> Self {
        self.folders.insert(
            path.to_owned(),
            (true, config.map(str::to_owned), head.map(str::to_owned)),
        );
        self
    }
    fn plain_folder(mut self, path: &str) -> Self {
        self.folders.insert(path.to_owned(), (false, None, None));
        self
    }
}

impl FolderProbe for FakeProbe {
    fn canonical_dir(&self, raw: &str) -> Option<PathBuf> {
        self.folders.contains_key(raw).then(|| PathBuf::from(raw))
    }
    fn is_git_root(&self, folder: &Path) -> bool {
        self.folders
            .get(folder.to_str().unwrap())
            .is_some_and(|f| f.0)
    }
    fn git_config(&self, folder: &Path) -> Option<String> {
        self.folders.get(folder.to_str().unwrap())?.1.clone()
    }
    fn origin_head(&self, folder: &Path) -> Option<String> {
        self.folders.get(folder.to_str().unwrap())?.2.clone()
    }
}

/// The skeleton files, in memory.
#[derive(Default)]
struct FakeFiles {
    files: RefCell<BTreeSet<PathBuf>>,
}

impl Files for FakeFiles {
    fn exists(&self, path: &Path) -> bool {
        self.files.borrow().iter().any(|f| f.starts_with(path))
    }
    fn is_symlink(&self, _: &Path) -> bool {
        false
    }
    fn read(&self, _: &Path) -> Option<String> {
        None
    }
    fn create_dir_all(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn write_new(&self, path: &Path, _: &str) -> Result<(), String> {
        self.files.borrow_mut().insert(path.to_path_buf());
        Ok(())
    }
    fn append(&self, _: &Path, _: &str) -> Result<(), String> {
        Ok(())
    }
}

const TEMPLATES: ProjectTemplates<'static> = ProjectTemplates {
    security_workflow: "security",
    gitignore: ".fogon-local\n",
};

const ORIGIN: &str = "[remote \"origin\"]\n\turl = git@github.com:acme/shop.git\n";

struct World {
    probe: FakeProbe,
    files: FakeFiles,
    folders: FakeFolders,
    baseline: usize,
}

impl World {
    fn new(probe: FakeProbe, folders: FakeFolders) -> Self {
        let files = FakeFiles::default();
        for (path, (git, ..)) in &probe.folders {
            if *git {
                files
                    .files
                    .borrow_mut()
                    .insert(PathBuf::from(path).join(".git"));
            }
        }
        let baseline = files.files.borrow().len();
        Self {
            probe,
            files,
            folders,
            baseline,
        }
    }
    /// Nothing was created on the disk.
    fn untouched(&self) -> bool {
        self.files.files.borrow().len() == self.baseline
    }
    fn add(&self, path: &str, name: Option<&str>) -> Result<AddedFolder, AddFolderError> {
        let ctx = FolderContext {
            home: Some(Path::new("/home/a")),
            probe: &self.probe,
            files: &self.files,
            folders: &self.folders,
            templates: &TEMPLATES,
        };
        add_project_folder(&ctx, &["listed".to_owned()], path, name)
    }
}

fn shop_world() -> World {
    World::new(
        FakeProbe::default().repo(
            "/home/a/shop",
            Some(ORIGIN),
            Some("ref: refs/remotes/origin/main\n"),
        ),
        FakeFolders::default(),
    )
}

#[test]
fn a_folder_with_a_project_file_is_registered_and_nothing_is_created() {
    let world = World::new(
        FakeProbe::default().repo("/home/a/shop", Some(ORIGIN), None),
        FakeFolders::with(&[]),
    );
    world.folders.projects.borrow_mut().insert(
        "/home/a/shop".into(),
        found("shop", "https://github.com/acme/shop"),
    );
    let added = world.add("/home/a/shop", None).unwrap();
    assert_eq!(added.name, "shop");
    assert!(added.created.is_empty());
    assert_eq!(
        *world.folders.opened.borrow(),
        [PathBuf::from("/home/a/shop")]
    );
    assert!(world.untouched());
}

#[test]
fn a_given_name_must_equal_the_one_of_the_project_file() {
    let world = shop_world();
    world.folders.projects.borrow_mut().insert(
        "/home/a/shop".into(),
        found("shop", "https://github.com/acme/shop"),
    );
    let error = world.add("/home/a/shop", Some("other")).unwrap_err();
    assert!(
        matches!(error, AddFolderError::NameMismatch { .. }),
        "{error:?}"
    );
    assert!(world.folders.opened.borrow().is_empty());
    assert!(world.add("/home/a/shop", Some("shop")).is_ok());
}

#[test]
fn a_clone_without_fogon_gets_the_skeleton_and_a_project_file() {
    let world = shop_world();
    let added = world.add("/home/a/shop", Some("shop")).unwrap();
    assert_eq!(added.name, "shop");
    assert_eq!(
        added.created,
        [
            ".fogon/adr/.gitkeep",
            ".fogon/contracts/.gitkeep",
            ".github/workflows/security.yml",
            ".gitignore",
            ".fogon/project.yaml"
        ]
    );
    let FolderProject::Found(draft) = world.folders.read_project(Path::new("/home/a/shop")) else {
        panic!("the project file was not written");
    };
    assert_eq!(draft.name, "shop");
    assert_eq!(draft.repos.len(), 1);
    assert_eq!(draft.repos[0].url, "https://github.com/acme/shop");
    assert_eq!(draft.repos[0].home, Some(true));
    assert_eq!(draft.base_branch.as_deref(), Some("main"));
    assert!(draft.team.is_empty());
    assert_eq!(
        *world.folders.opened.borrow(),
        [PathBuf::from("/home/a/shop")]
    );
}

#[test]
fn the_base_branch_is_develop_when_the_origin_head_is_unknown() {
    let world = World::new(
        FakeProbe::default().repo("/home/a/shop", Some(ORIGIN), None),
        FakeFolders::default(),
    );
    world.add("/home/a/shop", Some("shop")).unwrap();
    let FolderProject::Found(draft) = world.folders.read_project(Path::new("/home/a/shop")) else {
        panic!();
    };
    assert_eq!(draft.base_branch.as_deref(), Some("develop"));
}

#[test]
fn a_new_project_needs_a_valid_name() {
    let world = shop_world();
    assert!(matches!(
        world.add("/home/a/shop", None).unwrap_err(),
        AddFolderError::NameRequired
    ));
    assert!(matches!(
        world.add("/home/a/shop", Some("Not Valid")).unwrap_err(),
        AddFolderError::InvalidName(_)
    ));
    assert!(world.untouched(), "nothing was created");
}

#[test]
fn a_folder_outside_home_a_non_git_folder_or_one_without_a_github_origin_is_refused() {
    let world = World::new(
        FakeProbe::default()
            .repo("/elsewhere/shop", Some(ORIGIN), None)
            .repo("/home", Some(ORIGIN), None)
            .plain_folder("/home/a/plain")
            .repo("/home/a/nogit", None, None)
            .repo(
                "/home/a/gitlab",
                Some("[remote \"origin\"]\n\turl = https://gitlab.com/acme/x.git\n"),
                None,
            ),
        FakeFolders::default(),
    );
    for (path, why) in [
        ("/elsewhere/shop", "outside"),
        ("/home", "home itself"),
        ("/home/a/missing", "not a folder"),
    ] {
        assert!(
            matches!(
                world.add(path, Some("x")).unwrap_err(),
                AddFolderError::InvalidPath(_)
            ),
            "{why}"
        );
    }
    assert!(matches!(
        world.add("/home/a/plain", Some("x")).unwrap_err(),
        AddFolderError::NotGitRoot
    ));
    for path in ["/home/a/nogit", "/home/a/gitlab"] {
        assert!(
            matches!(
                world.add(path, Some("x")).unwrap_err(),
                AddFolderError::NoGithubOrigin
            ),
            "{path}"
        );
    }
    assert!(world.untouched());
    assert!(world.folders.opened.borrow().is_empty());
}

#[test]
fn a_name_already_used_or_a_folder_already_open_is_a_conflict() {
    let world = shop_world();
    assert!(matches!(
        world.add("/home/a/shop", Some("listed")).unwrap_err(),
        AddFolderError::Conflict(_)
    ));
    world.add("/home/a/shop", Some("shop")).unwrap();
    assert!(matches!(
        world.add("/home/a/shop", Some("shop")).unwrap_err(),
        AddFolderError::Conflict(_)
    ));
    // Another folder asking for the name of an opened one.
    let other = World::new(
        FakeProbe::default().repo("/home/a/two", Some(ORIGIN), None),
        FakeFolders::with(&[("/home/a/one", found("shop", "https://github.com/acme/one"))]),
    );
    assert!(matches!(
        other.add("/home/a/two", Some("shop")).unwrap_err(),
        AddFolderError::Conflict(_)
    ));
    assert!(other.untouched(), "nothing created on a conflict");
}

// ---- remove_project_folder ----------------------------------------------------------------

#[test]
fn removing_a_folder_project_takes_it_off_the_list_and_nothing_else() {
    let folders = FakeFolders::with(&[
        ("/home/a/one", found("one", "https://github.com/acme/one")),
        ("/home/a/two", found("two", "https://github.com/acme/two")),
    ]);
    let removed = remove_project_folder(&folders, &["listed".to_owned()], "one").unwrap();
    assert_eq!(removed.path, PathBuf::from("/home/a/one"));
    assert_eq!(*folders.opened.borrow(), [PathBuf::from("/home/a/two")]);
    // The folder's own file stays where it is.
    assert!(matches!(
        folders.read_project(Path::new("/home/a/one")),
        FolderProject::Found(_)
    ));
}

#[test]
fn a_project_listed_in_the_factory_cannot_be_removed_from_here() {
    let folders = FakeFolders::default();
    assert!(matches!(
        remove_project_folder(&folders, &["listed".to_owned()], "listed").unwrap_err(),
        RemoveFolderError::Listed
    ));
    assert!(matches!(
        remove_project_folder(&folders, &["listed".to_owned()], "nope").unwrap_err(),
        RemoveFolderError::Unknown
    ));
    assert_eq!(*folders.saves.borrow(), 0);
}

#[test]
fn a_folder_that_is_gone_is_removed_by_the_name_recorded_when_it_was_opened() {
    let folders = FakeFolders::default();
    folders
        .opened
        .borrow_mut()
        .push(PathBuf::from("/home/a/gone"));
    folders
        .record_name(Path::new("/home/a/gone"), "gone")
        .unwrap();
    // The folder is not there: its project file reads as missing.
    let removed = remove_project_folder(&folders, &[], "gone").unwrap();
    assert_eq!(removed.path, PathBuf::from("/home/a/gone"));
    assert!(folders.opened().unwrap().is_empty());
    assert_eq!(
        remove_project_folder(&folders, &[], "gone"),
        Err(RemoveFolderError::Unknown)
    );
}

#[test]
fn a_repository_whose_name_is_not_a_project_name_is_still_a_github_origin() {
    // fogondev/fogon.dev: the repository name has a dot, so it is no project name, but the
    // origin is a valid GitHub repository and the name comes from the project file or the request.
    let site = "[remote \"origin\"]\n\turl = https://github.com/acme/site.dev\n";
    let world = World::new(
        FakeProbe::default().repo("/home/a/site", Some(site), None),
        FakeFolders::with(&[]),
    );
    world.folders.projects.borrow_mut().insert(
        "/home/a/site".into(),
        found("site-dev", "https://github.com/acme/site.dev"),
    );
    let added = world.add("/home/a/site", None).unwrap();
    assert_eq!(added.name, "site-dev");

    let fresh = World::new(
        FakeProbe::default().repo("/home/a/site", Some(site), None),
        FakeFolders::with(&[]),
    );
    let created = fresh.add("/home/a/site", Some("site-dev")).unwrap();
    assert_eq!(created.name, "site-dev");
}
