//! `fogon init project` as a user runs it.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::path::Path;
use std::process::{Command, Stdio};

const SECURITY: &str = include_str!("../../../templates/ci/security.yml");

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn fogon(dir: &Path, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .current_dir(dir)
        .args(["init", "project"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A directory that looks like the root of a work tree (no git program involved).
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    dir
}

#[test]
fn an_empty_repository_gets_exactly_the_files_of_the_table() {
    let dir = repo();
    let run = fogon(dir.path(), &["--yes", "--no-input"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stdout
            .contains("create   .github/workflows/security.yml")
    );
    assert!(run.stdout.contains("Next: commit .fogon/ and .github/"));
    let root = dir.path();
    assert_eq!(
        std::fs::read_to_string(root.join(".fogon/adr/.gitkeep")).unwrap(),
        ""
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".fogon/contracts/.gitkeep")).unwrap(),
        ""
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".github/workflows/security.yml")).unwrap(),
        SECURITY
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".gitignore")).unwrap(),
        include_str!("../../../templates/project/gitignore")
    );
    let mut top: Vec<String> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    top.sort();
    assert_eq!(top, [".fogon", ".git", ".github", ".gitignore"]);
}

#[test]
fn without_yes_the_plan_is_printed_and_nothing_is_written() {
    let dir = repo();
    let run = fogon(dir.path(), &["--no-input"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("nothing written: pass --yes to write"));
    assert!(!dir.path().join(".fogon").exists());
}

#[test]
fn existing_files_are_kept_and_a_second_run_has_nothing_to_do() {
    let dir = repo();
    std::fs::write(dir.path().join(".gitignore"), "target\n.env\n").unwrap();
    std::fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    std::fs::write(dir.path().join(".github/workflows/security.yml"), "mine\n").unwrap();

    let first = fogon(dir.path(), &["--yes"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert!(first.stdout.contains("append   .gitignore"));
    assert!(
        first
            .stdout
            .contains("keep     .github/workflows/security.yml")
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".github/workflows/security.yml")).unwrap(),
        "mine\n"
    );
    let gitignore = std::fs::read_to_string(dir.path().join(".gitignore")).unwrap();
    assert!(gitignore.starts_with("target\n.env\n"));
    assert_eq!(gitignore.matches(".env").count(), 1);

    let second = fogon(dir.path(), &["--yes"]);
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    assert!(second.stdout.contains("nothing to do"));
    assert!(second.stdout.contains("already a Fogón home repository"));
}

#[test]
fn path_selects_the_directory() {
    let dir = repo();
    let elsewhere = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap();
    let run = fogon(elsewhere.path(), &["--path", path, "--yes"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(dir.path().join(".fogon/adr/.gitkeep").exists());
    assert!(!elsewhere.path().join(".fogon").exists());
}

#[test]
fn a_directory_that_is_not_a_git_root_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let run = fogon(dir.path(), &["--yes", "--no-input"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("is not the root of a git work tree"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn a_symlinked_gitignore_and_parent_are_skipped_and_nothing_is_written_outside() {
    use std::os::unix::fs::symlink;

    let dir = repo();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("ignore"), "keep\n").unwrap();
    std::fs::create_dir(outside.path().join("github")).unwrap();
    symlink(outside.path().join("ignore"), dir.path().join(".gitignore")).unwrap();
    symlink(outside.path().join("github"), dir.path().join(".github")).unwrap();

    let run = fogon(dir.path(), &["--yes", "--no-input"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("skip (symlink)   .gitignore"));
    assert!(
        run.stdout.contains(
            "skip (symlink)   .github/workflows/security.yml   (.github is a symbolic link"
        )
    );
    // Nothing went through the links.
    assert_eq!(
        std::fs::read_to_string(outside.path().join("ignore")).unwrap(),
        "keep\n"
    );
    assert_eq!(
        std::fs::read_dir(outside.path().join("github"))
            .unwrap()
            .count(),
        0
    );
    // The rest was still created inside the repository.
    assert!(dir.path().join(".fogon/adr/.gitkeep").exists());
    // `.github` was skipped, so the hint does not ask to commit it.
    let hint = run
        .stdout
        .lines()
        .find(|l| l.starts_with("Next:"))
        .expect("hint");
    assert!(
        hint.starts_with("Next: commit .fogon/, then add the project"),
        "{hint}"
    );
    assert!(!hint.contains(".github"), "{hint}");
}

#[cfg(unix)]
#[test]
fn a_symlinked_fogon_directory_is_not_written_through() {
    use std::os::unix::fs::symlink;

    let dir = repo();
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), dir.path().join(".fogon")).unwrap();

    let run = fogon(dir.path(), &["--yes", "--no-input"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("skip (symlink)   .fogon/adr/.gitkeep"));
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    assert!(
        run.stdout
            .contains("Next: commit .github/, then add the project")
    );
}
