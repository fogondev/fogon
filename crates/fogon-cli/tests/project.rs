//! `fogon project add` and `fogon project remove` as a user runs them (D93, D94): the real binary,
//! a temporary `HOME` and temporary clones. Never the real `~/.fogon`.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic
#![allow(clippy::format_push_string)] // a YAML text built with `format!` appends reads best

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

struct Machine {
    _dir: tempfile::TempDir,
    home: PathBuf,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join(".fogon")).unwrap();
        Self { _dir: dir, home }
    }

    fn config(&self) -> PathBuf {
        self.home.join(".fogon/factory.yaml")
    }

    fn list(&self) -> PathBuf {
        self.home.join(".fogon/folders.yaml")
    }

    /// A factory that lists one project, `listed`.
    fn write_factory(&self) {
        let text = "orchestrator:\n  mode: local\n  runtime:\n    launcher: host\nproviders:\n  - claude-code\nmemory:\n  repo: https://github.com/acme/project-memory\nagent_profiles:\n  - name: frontier\n    provider: claude-code\nprojects:\n  - name: listed\n    agent_profile: frontier\n    repos:\n      - url: https://github.com/acme/listed\n        home: true\n";
        std::fs::write(self.config(), text).unwrap();
    }

    /// A factory that is machine config only (D151): no `projects:`, no `agent_profiles:`.
    fn write_machine_factory(&self) {
        let text = "orchestrator:\n  mode: local\n  runtime:\n    launcher: host\nproviders:\n  - claude-code\nmemory:\n  repo: https://github.com/acme/project-memory\n";
        std::fs::write(self.config(), text).unwrap();
    }

    /// A git work tree (no git program involved) with the given `origin`.
    fn clone(&self, name: &str, origin: Option<&str>) -> PathBuf {
        let repo = self.home.join(name);
        std::fs::create_dir_all(repo.join(".git/refs/remotes/origin")).unwrap();
        let config = origin.map_or_else(
            || "[core]\n".to_owned(),
            |url| format!("[remote \"origin\"]\n\turl = {url}\n"),
        );
        std::fs::write(repo.join(".git/config"), config).unwrap();
        std::fs::write(
            repo.join(".git/refs/remotes/origin/HEAD"),
            "ref: refs/remotes/origin/main\n",
        )
        .unwrap();
        repo
    }

    fn fogon(&self, args: &[&str]) -> Run {
        self.fogon_with(args, &[])
    }

    fn fogon_with(&self, args: &[&str], env: &[(&str, &str)]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .envs(env.iter().copied())
            .args(["--config", self.config().to_str().unwrap()])
            .args(args)
            .output()
            .expect("the binary runs");
        Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

fn path_arg(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn a_folder_with_a_project_file_is_registered_and_nothing_is_created() {
    let machine = Machine::new();
    machine.write_factory();
    let repo = machine.clone("shop", Some("https://github.com/acme/shop.git"));
    let project =
        "schema: 1\nname: shop\nrepos:\n  - url: https://github.com/acme/shop\n    home: true\n";
    std::fs::create_dir_all(repo.join(".fogon")).unwrap();
    std::fs::write(repo.join(".fogon/project.yaml"), project).unwrap();
    let run = machine.fogon(&["project", "add", path_arg(&repo)]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("opened project shop"), "{}", run.stdout);
    assert!(!run.stdout.contains("created"), "{}", run.stdout);
    assert_eq!(
        std::fs::read_to_string(repo.join(".fogon/project.yaml")).unwrap(),
        project
    );
    assert!(!repo.join(".github").exists());
    let list = std::fs::read_to_string(machine.list()).unwrap();
    assert!(list.contains(path_arg(&repo)), "{list}");
}

#[test]
fn a_clone_without_fogon_gets_the_skeleton_and_a_project_file() {
    let machine = Machine::new();
    machine.write_factory();
    let repo = machine.clone("shop", Some("git@github.com:acme/shop.git"));
    let run = machine.fogon(&["project", "add", path_arg(&repo), "--name", "shop"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    for created in [
        ".fogon/adr/.gitkeep",
        ".fogon/contracts/.gitkeep",
        ".github/workflows/security.yml",
        ".fogon/project.yaml",
    ] {
        assert!(run.stdout.contains(created), "{created}: {}", run.stdout);
        assert!(repo.join(created).exists(), "{created}");
    }
    let file = std::fs::read_to_string(repo.join(".fogon/project.yaml")).unwrap();
    assert!(file.contains("name: \"shop\""), "{file}");
    assert!(
        file.contains("url: \"https://github.com/acme/shop\""),
        "{file}"
    );
    assert!(file.contains("home: true"), "{file}");
    assert!(file.contains("base_branch: \"main\""), "{file}");
    assert!(run.stdout.contains("fogon sync"), "{}", run.stdout);
}

#[test]
fn a_relative_path_is_taken_from_the_current_folder() {
    let machine = Machine::new();
    machine.write_factory();
    machine.clone("shop", Some("https://github.com/acme/shop"));
    let run = machine.fogon(&["project", "add", "shop", "--name", "shop"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

#[test]
fn what_cannot_be_opened_is_refused_and_nothing_is_written() {
    let machine = Machine::new();
    machine.write_factory();
    let plain = machine.home.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let gitlab = machine.clone("gitlab", Some("https://gitlab.com/acme/x.git"));
    let none = machine.clone("none", None);
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir(outside.path().join(".git")).unwrap();
    for (path, why) in [
        (path_arg(&plain), "git work tree"),
        (path_arg(&gitlab), "github.com"),
        (path_arg(&none), "github.com"),
        (path_arg(&machine.home.join("missing")), "existing folder"),
    ] {
        let run = machine.fogon(&["project", "add", path, "--name", "x"]);
        assert_eq!(run.code, Some(1), "{path}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{path}: {}", run.stderr);
    }
    // Outside HOME.
    let run = machine.fogon(&["project", "add", path_arg(outside.path()), "--name", "x"]);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("inside your home"), "{}", run.stderr);
    assert!(!machine.list().exists());
    assert!(!gitlab.join(".fogon").exists() && !none.join(".fogon").exists());
}

#[test]
fn a_name_in_use_or_a_folder_already_open_is_refused() {
    let machine = Machine::new();
    machine.write_factory();
    let one = machine.clone("one", Some("https://github.com/acme/one"));
    let two = machine.clone("two", Some("https://github.com/acme/two"));
    let ok = machine.fogon(&["project", "add", path_arg(&one), "--name", "one"]);
    assert_eq!(ok.code, Some(0), "{}", ok.stderr);
    let again = machine.fogon(&["project", "add", path_arg(&one), "--name", "one"]);
    assert_eq!(again.code, Some(1));
    assert!(again.stderr.contains("already open"), "{}", again.stderr);
    for taken in ["one", "listed"] {
        let run = machine.fogon(&["project", "add", path_arg(&two), "--name", taken]);
        assert_eq!(run.code, Some(1), "{taken}");
        assert!(run.stderr.contains("already named"), "{}", run.stderr);
    }
    assert!(
        !two.join(".fogon").exists(),
        "nothing was created for a refused name"
    );
    let missing = machine.fogon(&["project", "add", path_arg(&two)]);
    assert_eq!(missing.code, Some(1));
    assert!(
        missing.stderr.contains("name is required"),
        "{}",
        missing.stderr
    );
}

#[test]
fn remove_takes_a_folder_project_off_the_list_and_leaves_the_folder_alone() {
    let machine = Machine::new();
    machine.write_factory();
    let repo = machine.clone("shop", Some("https://github.com/acme/shop"));
    assert_eq!(
        machine
            .fogon(&["project", "add", path_arg(&repo), "--name", "shop"])
            .code,
        Some(0)
    );
    let before = std::fs::read_to_string(repo.join(".fogon/project.yaml")).unwrap();
    let run = machine.fogon(&["project", "remove", "shop"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stdout.contains("removed project shop"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("fogon sync"), "{}", run.stdout);
    assert_eq!(
        std::fs::read_to_string(repo.join(".fogon/project.yaml")).unwrap(),
        before
    );
    assert!(
        !std::fs::read_to_string(machine.list())
            .unwrap()
            .contains("shop")
    );
    let again = machine.fogon(&["project", "remove", "shop"]);
    assert_eq!(again.code, Some(1));
    assert!(again.stderr.contains("no such project"), "{}", again.stderr);
}

#[test]
fn a_project_listed_in_factory_yaml_cannot_be_removed_from_here() {
    let machine = Machine::new();
    machine.write_factory();
    let run = machine.fogon(&["project", "remove", "listed"]);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("factory.yaml"), "{}", run.stderr);
}

// ---- sync sees the folder projects -----------------------------------------------------------

#[test]
fn sync_creates_the_projects_of_the_opened_folders_and_a_removal_deletes_nothing() {
    let machine = Machine::new();
    machine.write_factory();
    let repo = machine.clone("shop", Some("https://github.com/acme/shop"));
    let state = machine.home.join("state.db");
    let sync = |extra: &[&str]| {
        let mut args = vec!["--state", path_arg(&state), "sync"];
        args.extend_from_slice(extra);
        machine.fogon(&args)
    };
    let before = sync(&[]);
    assert_eq!(before.code, Some(0), "{}{}", before.stdout, before.stderr);
    assert!(!before.stdout.contains("shop"), "{}", before.stdout);
    let added = machine.fogon(&["project", "add", path_arg(&repo), "--name", "shop"]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    assert!(
        added
            .stdout
            .contains("to apply the project to the orchestrator"),
        "{}",
        added.stdout
    );
    let plan = sync(&[]);
    assert_eq!(plan.code, Some(0), "{}{}", plan.stdout, plan.stderr);
    assert!(plan.stdout.contains("+ create shop"), "{}", plan.stdout);
    let fingerprint = plan
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("Plan fingerprint: "))
        .expect("a fingerprint")
        .to_owned();
    let applied = sync(&["--apply", &fingerprint]);
    assert_eq!(
        applied.code,
        Some(0),
        "{}{}",
        applied.stdout,
        applied.stderr
    );
    let removed = machine.fogon(&["project", "remove", "shop"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert!(
        removed.stdout.contains("deletes nothing"),
        "{}",
        removed.stdout
    );
    let after = sync(&[]);
    assert!(
        after.stdout.contains("shop"),
        "{}{}",
        after.stdout,
        after.stderr
    );
    assert!(after.stdout.contains("left as it is"), "{}", after.stdout);
    assert!(!after.stdout.contains("archive"), "{}", after.stdout);
}

#[test]
fn a_symlinked_fogon_is_refused_and_nothing_is_written_through_it() {
    let machine = Machine::new();
    machine.write_factory();
    let outside = tempfile::tempdir().unwrap();
    let repo = machine.clone("b", Some("https://github.com/a/b"));
    std::os::unix::fs::symlink(outside.path(), repo.join(".fogon")).unwrap();
    let run = machine.fogon(&["project", "add", path_arg(&repo), "--name", "b"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    assert!(!machine.list().exists(), "the folder was not registered");

    // The project file itself a link to a file that does not exist yet.
    let other = machine.clone("c", Some("https://github.com/a/c"));
    std::fs::create_dir_all(other.join(".fogon")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("stolen.yaml"),
        other.join(".fogon/project.yaml"),
    )
    .unwrap();
    let run = machine.fogon(&["project", "add", path_arg(&other), "--name", "c"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    assert!(!machine.list().exists());
}

#[test]
fn a_legacy_factory_still_syncs_with_one_warning_naming_export() {
    let machine = Machine::new();
    machine.write_factory();
    let state = machine.home.join("state.db");
    let plan = machine.fogon(&["--state", path_arg(&state), "sync"]);
    assert_eq!(plan.code, Some(0), "{}{}", plan.stdout, plan.stderr);
    // The definitions are not lost: the listed project is still planned.
    assert!(plan.stdout.contains("+ create listed"), "{}", plan.stdout);
    let warnings: Vec<&str> = plan
        .stderr
        .lines()
        .filter(|line| line.contains("factory.yaml still defines"))
        .collect();
    assert_eq!(warnings.len(), 1, "{}", plan.stderr);
    assert!(warnings[0].contains("fogon export"), "{}", warnings[0]);
}

#[test]
fn a_machine_config_factory_syncs_a_folder_project_with_the_fallback_agent_and_no_warning() {
    let machine = Machine::new();
    machine.write_machine_factory();
    let repo = machine.clone("shop", Some("https://github.com/acme/shop"));
    let added = machine.fogon(&["project", "add", path_arg(&repo), "--name", "shop"]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let state = machine.home.join("state.db");
    let plan = machine.fogon(&["--state", path_arg(&state), "sync"]);
    assert_eq!(plan.code, Some(0), "{}{}", plan.stdout, plan.stderr);
    assert!(plan.stdout.contains("+ create shop"), "{}", plan.stdout);
    assert!(!plan.stderr.contains("warning"), "{}", plan.stderr);
}

#[test]
fn a_later_edit_of_the_repos_or_the_name_in_project_yaml_warns_and_never_overwrites() {
    let machine = Machine::new();
    machine.write_machine_factory();
    let repo = machine.clone("shop", Some("https://github.com/acme/shop"));
    let added = machine.fogon(&["project", "add", path_arg(&repo), "--name", "shop"]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let state = machine.home.join("state.db");
    let sync = |extra: &[&str]| {
        let mut args = vec!["--state", path_arg(&state), "sync"];
        args.extend_from_slice(extra);
        machine.fogon(&args)
    };
    let plan = sync(&[]);
    let fingerprint = plan
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("Plan fingerprint: "))
        .expect("a fingerprint")
        .to_owned();
    assert_eq!(sync(&["--apply", &fingerprint]).code, Some(0));

    // The repo's file now says another repository and another name.
    let file = repo.join(".fogon/project.yaml");
    let text = std::fs::read_to_string(&file).unwrap();
    let edited = text
        .replace(
            "https://github.com/acme/shop",
            "https://github.com/acme/moved",
        )
        .replace("name: \"shop\"", "name: \"store\"");
    assert_ne!(edited, text);
    std::fs::write(&file, edited).unwrap();

    let after = sync(&[]);
    assert_eq!(after.code, Some(0), "{}{}", after.stdout, after.stderr);
    assert!(
        after.stdout.contains("lists other repositories"),
        "{}",
        after.stdout
    );
    assert!(after.stderr.contains("\"store\""), "{}", after.stderr);
    assert!(
        !after.stdout.contains("+ create") && !after.stdout.contains("~ update"),
        "nothing is overwritten and no project is created: {}",
        after.stdout
    );
}
