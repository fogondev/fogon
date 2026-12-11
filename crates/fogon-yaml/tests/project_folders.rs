//! `.fogon/project.yaml`, `~/.fogon/folders.yaml` and the disk adapters of the project-folder
//! ports (D93, D94).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fs;
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{
    FactorySourceError, FolderProbe, FolderProject, ProjectFolders,
};
use fogon_core::factory::domain::{ProjectDraft, RepoDraft};
use fogon_yaml::{DiskFolders, DiskProbe, parse_project, render_project};

const FULL: &str = "schema: 1
name: shop
repos:
  - url: https://github.com/acme/shop
    home: true
  - url: https://github.com/acme/shop-api
team: [architect, dev]
integration_gate: devops
base_branch: main
";

fn minimal() -> ProjectDraft {
    ProjectDraft {
        name: "shop".into(),
        repos: vec![RepoDraft {
            url: "https://github.com/acme/shop".into(),
            home: Some(true),
        }],
        agent_profile: None,
        done_criteria: Vec::new(),
        team: vec![],
        integration_gate: None,
        base_branch: None,
    }
}

#[allow(clippy::needless_pass_by_value)]
fn message(error: FactorySourceError) -> String {
    error.to_string()
}

#[test]
fn a_project_file_has_the_fields_of_a_listed_project_plus_the_schema() {
    let draft = parse_project("p.yaml", FULL).unwrap();
    assert_eq!(draft.name, "shop");
    assert_eq!(draft.repos.len(), 2);
    assert_eq!(draft.repos[0].home, Some(true));
    assert_eq!(draft.repos[1].home, None);
    assert_eq!(draft.team, ["architect", "dev"]);
    assert_eq!(draft.integration_gate.as_deref(), Some("devops"));
    assert_eq!(draft.base_branch.as_deref(), Some("main"));
    let short = parse_project(
        "p.yaml",
        "schema: 1\nname: a\nrepos: [{url: u, home: true}]\n",
    )
    .unwrap();
    assert!(
        short.team.is_empty() && short.base_branch.is_none() && short.integration_gate.is_none()
    );
}

#[test]
fn the_schema_is_required_and_must_be_one() {
    let error = message(parse_project("p.yaml", "name: a\nrepos: []\n").unwrap_err());
    assert!(
        error.contains("p.yaml") && error.contains("schema"),
        "{error}"
    );
    let error = message(parse_project("p.yaml", "schema: 2\nname: a\nrepos: []\n").unwrap_err());
    assert!(error.contains("schema"), "{error}");
}

#[test]
fn unknown_keys_are_rejected_like_the_factory_parser_does() {
    for text in [
        "schema: 1\nname: a\nrepos: []\nnope: 1\n",
        "schema: 1\nname: a\nrepos: [{url: u, nope: 1}]\n",
    ] {
        let error = message(parse_project("p.yaml", text).unwrap_err());
        assert!(error.contains("unknown field"), "{error}");
    }
    // The same guards as the factory file: duplicate keys and a second document.
    assert!(parse_project("p.yaml", "schema: 1\nschema: 1\nname: a\nrepos: []\n").is_err());
    assert!(parse_project("p.yaml", "schema: 1\nname: a\nrepos: []\n---\nschema: 1\n").is_err());
}

#[test]
fn rendering_then_parsing_gives_the_same_project() {
    for draft in [minimal(), {
        let mut full = parse_project("p.yaml", FULL).unwrap();
        full.name = "quote\"d".into();
        full
    }] {
        let text = render_project(&draft);
        assert!(text.contains("\nschema: 1\n"), "{text}");
        assert_eq!(parse_project("p.yaml", &text).unwrap(), draft);
    }
}

// ---- the disk adapters -----------------------------------------------------------------------

struct Machine {
    _dir: tempfile::TempDir,
    home: PathBuf,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        fs::create_dir_all(home.join(".fogon")).unwrap();
        Self { _dir: dir, home }
    }
    fn list(&self) -> PathBuf {
        self.home.join(".fogon/folders.yaml")
    }
    fn folders(&self) -> DiskFolders {
        DiskFolders::new(self.list(), 1_700_000_000_000)
    }
    fn folder(&self, name: &str, project: Option<&str>) -> PathBuf {
        let folder = self.home.join(name);
        fs::create_dir_all(folder.join(".fogon")).unwrap();
        if let Some(text) = project {
            fs::write(folder.join(".fogon/project.yaml"), text).unwrap();
        }
        folder
    }
}

#[test]
fn the_list_of_folders_round_trips_and_no_list_is_an_empty_one() {
    let machine = Machine::new();
    let folders = machine.folders();
    assert_eq!(folders.opened().unwrap(), Vec::<PathBuf>::new());
    let two = vec![machine.home.join("a"), machine.home.join("b")];
    folders.save_opened(&two).unwrap();
    assert_eq!(folders.opened().unwrap(), two);
    let text = fs::read_to_string(machine.list()).unwrap();
    assert!(text.contains("\nschema: 1\nfolders:\n"), "{text}");
    // Saving again keeps the previous list as a private backup next to it.
    folders.save_opened(&two[..1]).unwrap();
    let backups: Vec<_> = fs::read_dir(machine.home.join(".fogon"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("folders.yaml.") && name.contains(".bak"))
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
}

#[test]
fn a_list_that_is_not_valid_is_an_error_that_names_the_file() {
    let machine = Machine::new();
    fs::write(machine.list(), "folders: [a]\nnope: 1\n").unwrap();
    let error = machine.folders().opened().unwrap_err().to_string();
    assert!(error.contains("folders.yaml"), "{error}");
    fs::write(machine.list(), "schema: 1\nfolders: [relative/path]\n").unwrap();
    assert!(
        machine.folders().opened().is_err(),
        "paths must be absolute"
    );
}

#[test]
fn a_project_file_is_read_missing_invalid_or_found() {
    let machine = Machine::new();
    let folders = machine.folders();
    assert_eq!(
        folders.read_project(&machine.home.join("gone")),
        FolderProject::Missing
    );
    let none = machine.folder("none", None);
    assert_eq!(folders.read_project(&none), FolderProject::Missing);
    let bad = machine.folder("bad", Some("schema: 1\nname: a\nrepos: []\nnope: 1\n"));
    match folders.read_project(&bad) {
        FolderProject::Invalid(why) => {
            assert!(why.contains("unknown field"), "{why}");
            assert!(!why.contains(machine.home.to_str().unwrap()) || why.contains("project.yaml"));
        }
        other => panic!("{other:?}"),
    }
    let good = machine.folder("good", Some(FULL));
    assert!(matches!(folders.read_project(&good), FolderProject::Found(p) if p.name == "shop"));
}

#[test]
fn writing_a_project_file_creates_it_once_and_never_overwrites() {
    let machine = Machine::new();
    let folders = machine.folders();
    let folder = machine.folder("new", None);
    folders.write_project(&folder, &minimal()).unwrap();
    assert!(matches!(
        folders.read_project(&folder),
        FolderProject::Found(p) if p == minimal()
    ));
    assert!(folders.write_project(&folder, &minimal()).is_err());
}

#[test]
fn the_probe_accepts_only_canonical_existing_folders_and_reads_git_files() {
    let machine = Machine::new();
    let probe = DiskProbe;
    let repo = machine.home.join("repo");
    fs::create_dir_all(repo.join(".git/refs/remotes/origin")).unwrap();
    fs::write(repo.join(".git/config"), "[core]\n").unwrap();
    fs::write(
        repo.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    )
    .unwrap();
    let raw = repo.to_str().unwrap();
    assert_eq!(probe.canonical_dir(raw), Some(repo.clone()));
    assert_eq!(probe.canonical_dir(&format!("{raw}/")), None);
    assert_eq!(probe.canonical_dir(&format!("{raw}/../repo")), None);
    assert_eq!(probe.canonical_dir("relative"), None);
    assert_eq!(
        probe.canonical_dir(machine.home.join("nope").to_str().unwrap()),
        None
    );
    assert!(probe.is_git_root(&repo));
    assert!(!probe.is_git_root(&machine.home));
    assert_eq!(probe.git_config(&repo).as_deref(), Some("[core]\n"));
    assert_eq!(
        probe.origin_head(&repo).as_deref(),
        Some("ref: refs/remotes/origin/main\n")
    );
    // A link is not a canonical path.
    let link = machine.home.join("link");
    std::os::unix::fs::symlink(&repo, &link).unwrap();
    assert_eq!(probe.canonical_dir(link.to_str().unwrap()), None);
    assert_eq!(probe.origin_head(Path::new("/nonexistent")), None);
}

#[test]
fn the_list_sits_beside_a_factory_file_of_a_fogon_folder_only() {
    let beside =
        |config: &str| DiskFolders::beside(Path::new(config), 0).map(|f| f.path().to_owned());
    assert_eq!(
        beside("/home/a/.fogon/factory.yaml"),
        Some(PathBuf::from("/home/a/.fogon/folders.yaml"))
    );
    assert_eq!(beside("/tmp/x/factory.yaml"), None);
    assert_eq!(beside("factory.yaml"), None);
    assert_eq!(
        DiskFolders::of_home(Path::new("/home/a"), 0).path(),
        Path::new("/home/a/.fogon/folders.yaml")
    );
}

#[test]
fn a_recorded_name_survives_other_changes_and_goes_with_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let list = DiskFolders::new(dir.path().join("folders.yaml"), 1);
    let (a, b) = (PathBuf::from("/home/u/a"), PathBuf::from("/home/u/b"));
    list.save_opened(&[a.clone(), b.clone()]).unwrap();
    list.record_name(&a, "alpha").unwrap();
    assert_eq!(list.recorded_name(&a).as_deref(), Some("alpha"));
    assert_eq!(list.recorded_name(&b), None);
    // Saving the list again keeps the name of a folder that stays and drops the one of a folder
    // that leaves.
    list.save_opened(std::slice::from_ref(&a)).unwrap();
    assert_eq!(list.recorded_name(&a).as_deref(), Some("alpha"));
    list.save_opened(std::slice::from_ref(&b)).unwrap();
    list.save_opened(&[a.clone(), b]).unwrap();
    assert_eq!(list.recorded_name(&a), None);
    // A list of plain paths (schema 1 as it was) still reads.
    std::fs::write(list.path(), "schema: 1\nfolders:\n  - /home/u/a\n").unwrap();
    assert_eq!(list.opened().unwrap(), [a]);
}

#[test]
fn a_project_file_behind_a_link_is_neither_read_nor_written() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let list = DiskFolders::new(dir.path().join("folders.yaml"), 1);
    let linked = dir.path().join("linked");
    std::fs::create_dir(&linked).unwrap();
    std::os::unix::fs::symlink(outside.path(), linked.join(".fogon")).unwrap();
    assert!(matches!(
        list.read_project(&linked),
        FolderProject::Invalid(_)
    ));
    assert!(list.write_project(&linked, &minimal()).is_err());
    let file = dir.path().join("file");
    std::fs::create_dir_all(file.join(".fogon")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("p.yaml"),
        file.join(".fogon/project.yaml"),
    )
    .unwrap();
    assert!(matches!(
        list.read_project(&file),
        FolderProject::Invalid(_)
    ));
    assert!(list.write_project(&file, &minimal()).is_err());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn concurrent_replaces_of_one_file_never_share_a_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("folders.yaml");
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..16)
            .map(|n| {
                let target = &target;
                scope.spawn(move || {
                    for round in 0..20 {
                        fogon_yaml::atomic::replace(target, &format!("write {n}.{round}\n"), None)
                            .unwrap();
                    }
                })
            })
            .collect();
        for run in runs {
            run.join().unwrap();
        }
    });
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, ["folders.yaml"], "no temporary file is left");
}
