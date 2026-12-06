//! The eval image's build context on disk: the files the root `.dockerignore`
//! admits, read from the working tree so a dirty file changes the image tag (N18).

use std::io;
use std::path::Path;

/// The Dockerfile's path, relative to the repository root.
pub const DOCKERFILE: &str = "evals/harness/Dockerfile";
/// The allow-list at the repository root, where every Docker builder reads it.
pub const DOCKERIGNORE: &str = ".dockerignore";

/// A file of the build context: its path relative to the repository root, and its content.
pub(crate) type ContextFile = (String, Vec<u8>);

/// Every file of the build context as `(path relative to root, content)`, or `None` when `root`
/// has no eval Dockerfile (it is not a Fogón source tree). The context is what the allow-list
/// admits (`!path` lines), plus the allow-list itself.
///
/// # Errors
///
/// The I/O error of a file that cannot be read.
pub fn image_context(root: &Path) -> io::Result<Option<Vec<ContextFile>>> {
    let Ok(list) = std::fs::read_to_string(root.join(DOCKERIGNORE)) else {
        return Ok(None);
    };
    if !root.join(DOCKERFILE).is_file() {
        return Ok(None);
    }
    let mut files = Vec::new();
    for admitted in list.lines().filter_map(|l| l.trim().strip_prefix('!')) {
        collect(root, admitted.trim_matches('/'), &mut files)?;
    }
    collect(root, DOCKERIGNORE, &mut files)?;
    files.sort();
    files.dedup_by(|a, b| a.0 == b.0);
    Ok(Some(files))
}

fn collect(root: &Path, relative: &str, files: &mut Vec<ContextFile>) -> io::Result<()> {
    let path = root.join(relative);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return Ok(());
    };
    if meta.is_file() {
        files.push((relative.to_owned(), std::fs::read(&path)?));
    } else if meta.is_dir() {
        for entry in std::fs::read_dir(&path)? {
            let name = entry?.file_name();
            let name = name.to_string_lossy();
            if name != "target" && name != ".git" {
                collect(root, &format!("{relative}/{name}"), files)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use super::*;

    fn write(root: &Path, path: &str, content: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn it_reads_exactly_what_the_allow_list_admits_from_the_working_tree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(image_context(root).unwrap(), None);
        write(
            root,
            DOCKERIGNORE,
            "*\n!Cargo.lock\n!crates\n!evals/harness\n",
        );
        write(root, DOCKERFILE, "FROM x");
        write(root, "Cargo.lock", "lock");
        write(root, "crates/a/src/lib.rs", "a");
        write(root, "crates/a/target/junk", "junk");
        write(root, "notes.txt", "not admitted");
        write(root, ".env", "SECRET=1");
        let paths: Vec<String> = image_context(root)
            .unwrap()
            .unwrap()
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(
            paths,
            [
                DOCKERIGNORE,
                "Cargo.lock",
                "crates/a/src/lib.rs",
                DOCKERFILE
            ]
        );
    }
}
