//! The commit a `fogon` was built from. Shared by `build.rs` (which resolves it) and the binary
//! (which only formats it), so it holds no dependency.

#![allow(dead_code, reason = "each of build.rs and the binary uses a part")]

use std::path::Path;
use std::process::Command;

/// What the build records when it cannot tell.
pub(crate) const UNKNOWN: &str = "unknown";

/// The commit of the checkout at `dir`: `FOGON_BUILD_COMMIT` when set (a build from a tarball),
/// else `git rev-parse HEAD` (not looking above `ceiling`); `unknown` without git, without a repository or on any other answer.
pub(crate) fn resolve(
    dir: &Path,
    git: &str,
    forced: Option<&str>,
    ceiling: Option<&Path>,
) -> String {
    if let Some(forced) = forced {
        return hex_commit(forced);
    }
    let mut command = Command::new(git);
    command.arg("-C").arg(dir).args(["rev-parse", "HEAD"]);
    if let Some(ceiling) = ceiling {
        command.env("GIT_CEILING_DIRECTORIES", ceiling);
    }
    command
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map_or_else(
            || UNKNOWN.to_owned(),
            |out| hex_commit(&String::from_utf8_lossy(&out.stdout)),
        )
}

/// The text as a commit id (lowercase hex, 7 to 64 digits), else `unknown`.
fn hex_commit(text: &str) -> String {
    let text = text.trim().to_ascii_lowercase();
    if (7..=64).contains(&text.len()) && text.chars().all(|c| c.is_ascii_hexdigit()) {
        text
    } else {
        UNKNOWN.to_owned()
    }
}

/// The seven-digit form shown in `--version`.
pub(crate) fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn a_checkout_gives_its_head() {
        let tmp = tempfile::tempdir().unwrap();
        git(tmp.path(), &["init", "-q"]);
        git(tmp.path(), &["commit", "-q", "--allow-empty", "-m", "x"]);
        let out = Command::new("git")
            .arg("-C")
            .arg(tmp.path())
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let head = String::from_utf8(out.stdout).unwrap().trim().to_owned();
        assert_eq!(
            resolve(tmp.path(), "git", None, Some(tmp.path().parent().unwrap())),
            head
        );
        assert_eq!(short(&head), &head[..7]);
    }

    #[test]
    fn no_repository_gives_unknown() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = tmp.path().join("src");
        std::fs::create_dir(&inner).unwrap();
        // The ceiling keeps git from finding a repository above the scratch directory.
        assert_eq!(resolve(&inner, "git", None, Some(tmp.path())), UNKNOWN);
    }

    #[test]
    fn no_git_gives_unknown() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve(tmp.path(), "no-such-git-program", None, None),
            UNKNOWN
        );
    }

    #[test]
    fn a_forced_commit_wins_and_only_hex_is_trusted() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve(tmp.path(), "git", Some("ABCDEF1234"), None),
            "abcdef1234"
        );
        assert_eq!(
            resolve(tmp.path(), "no-git", Some("not a commit"), None),
            UNKNOWN
        );
        assert_eq!(short(UNKNOWN), UNKNOWN);
    }
}
