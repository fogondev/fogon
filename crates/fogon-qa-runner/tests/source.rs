//! The `Source` adapter against a local bare repository (AC 29).
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use fogon_core::qa::application::Source;
use fogon_qa_runner::StdSource;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_clear()
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Remote {
    _root: tempfile::TempDir,
    url: String,
    first: String,
    tip: String,
    other: String,
}

/// A bare repository with `fogon/FOGO-1` (two commits, a tag) and `qa/FOGO-1` (one more commit).
fn remote() -> Remote {
    let root = tempfile::tempdir().unwrap();
    let work = root.path().join("work");
    fs::create_dir(&work).unwrap();
    git(&work, &["init", "-q", "-b", "fogon/FOGO-1"]);
    fs::create_dir_all(work.join(".fogon/reviews")).unwrap();
    fs::write(work.join(".fogon/reviews/a.md"), "a").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "one"]);
    let first = git(&work, &["rev-parse", "HEAD"]);
    git(&work, &["tag", "v1"]);
    fs::write(work.join("b.txt"), "b").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "two"]);
    let tip = git(&work, &["rev-parse", "HEAD"]);
    git(&work, &["switch", "-q", "-c", "qa/FOGO-1"]);
    fs::write(work.join("c.txt"), "c").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "qa"]);
    let other = git(&work, &["rev-parse", "HEAD"]);
    let bare = root.path().join("remote.git");
    git(
        root.path(),
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    Remote {
        url: bare.display().to_string(),
        _root: root,
        first,
        tip,
        other,
    }
}

fn source(tmp: &Path) -> StdSource {
    StdSource::new(Box::new(|_| Ok("https://github.com/o/r".to_owned())))
        .allowing_local_paths()
        .in_tmp(tmp.to_path_buf())
}

#[test]
fn the_tip_is_read_from_the_remote_and_only_that_sha_is_fetched_without_tags() {
    let remote = remote();
    let tmp = tempfile::tempdir().unwrap();
    let source = source(tmp.path());
    let tip = source.tip(&remote.url, "fogon/FOGO-1").unwrap();
    assert_eq!(tip, remote.tip);
    assert!(source.tip(&remote.url, "fogon/NOPE-9").is_err());
    let clone = source.fetch(&remote.url, &tip).unwrap();
    let path = clone.path().to_path_buf();
    assert!(clone.contains(&remote.first, &tip).unwrap());
    assert!(clone.contains(&tip, &tip).unwrap());
    // A commit of another branch is not in the clone at all, and no tag came with it.
    assert!(!clone.contains(&remote.other, &tip).unwrap());
    assert_eq!(git(&path, &["tag"]), "");
    assert_eq!(
        clone.fogon_files(&tip).unwrap(),
        [".fogon/reviews/a.md".to_owned()]
    );
    clone.checkout(&tip).unwrap();
    let state = clone.state(&tip).unwrap();
    assert_eq!((state.head.as_str(), state.status.len()), (tip.as_str(), 0));
    assert!(!path.join(".git/hooks").exists(), "no template, no hooks");
}

#[test]
fn a_change_in_the_clone_shows_in_its_state() {
    let remote = remote();
    let tmp = tempfile::tempdir().unwrap();
    let source = source(tmp.path());
    let clone = source.fetch(&remote.url, &remote.tip).unwrap();
    clone.checkout(&remote.tip).unwrap();
    let before = clone.state(&remote.tip).unwrap();
    fs::write(clone.path().join("planted.rs"), "x").unwrap();
    fs::write(clone.path().join("b.txt"), "changed").unwrap();
    let after = clone.state(&remote.tip).unwrap();
    assert_eq!(after.head, before.head);
    assert_eq!(after.tree, before.tree);
    assert_eq!(after.status, ["b.txt".to_owned(), "planted.rs".to_owned()]);
}

#[test]
fn clone_directories_are_private_and_gone_after_the_run() {
    let remote = remote();
    let tmp = tempfile::tempdir().unwrap();
    let source = source(tmp.path());
    let clone = source.fetch(&remote.url, &remote.tip).unwrap();
    let root = clone.path().parent().unwrap().to_path_buf();
    assert_eq!(
        fs::metadata(&root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(root.join("home"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert!(root.starts_with(fs::canonicalize(tmp.path()).unwrap()));
    drop(clone);
    assert!(!root.exists());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn a_remote_that_does_not_exist_fails_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let source = source(tmp.path());
    let error = source.tip("/no/such/repo", "fogon/FOGO-1").unwrap_err();
    // The failure carries git's own reason, not only the subcommand.
    assert!(
        error.starts_with("git ls-remote failed: git said: \""),
        "{error}"
    );
    assert!(error.ends_with('"') && error.len() > 40, "{error}");
    assert!(source.fetch("/no/such/repo", &"a".repeat(40)).is_err());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn the_release_adapter_refuses_a_local_path() {
    let remote = remote();
    let tmp = tempfile::tempdir().unwrap();
    let source = StdSource::new(Box::new(|_| Ok(String::new()))).in_tmp(tmp.path().to_path_buf());
    assert!(source.tip(&remote.url, "fogon/FOGO-1").is_err());
}
