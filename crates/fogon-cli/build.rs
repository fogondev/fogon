//! Records the commit the binary is built from (`FOGON_BUILD_COMMIT`, D85: every run's recipe
//! names it). `unknown` without git or a repository; `FOGON_BUILD_COMMIT` in the environment
//! forces it (a build from a tarball).

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "src/sandbox/commit.rs"]
mod commit;

fn git_path(dir: &Path, what: &str) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--git-path", what])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    Some(if path.is_absolute() {
        path
    } else {
        dir.join(path)
    })
}

fn main() {
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let forced = std::env::var("FOGON_BUILD_COMMIT").ok();
    println!("cargo:rerun-if-env-changed=FOGON_BUILD_COMMIT");
    println!("cargo:rerun-if-changed=build.rs");
    // A new commit moves HEAD, or the branch ref HEAD names, or `packed-refs`.
    if let Some(head) = git_path(&dir, "HEAD") {
        println!("cargo:rerun-if-changed={}", head.display());
        if let Ok(text) = std::fs::read_to_string(&head)
            && let Some(name) = text.trim().strip_prefix("ref: ")
            && let Some(reference) = git_path(&dir, name)
        {
            println!("cargo:rerun-if-changed={}", reference.display());
        }
    }
    if let Some(packed) = git_path(&dir, "packed-refs") {
        println!("cargo:rerun-if-changed={}", packed.display());
    }
    let commit = commit::resolve(&dir, "git", forced.as_deref(), None);
    println!("cargo:rustc-env=FOGON_BUILD_COMMIT={commit}");
    println!(
        "cargo:rustc-env=FOGON_BUILD_COMMIT_SHORT={}",
        commit::short(&commit)
    );
}
