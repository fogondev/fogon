use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, Path};

use fogon_core::qa::application::EvidenceStore;

/// Evidence files under `--out`. A file that exists is never overwritten or written through, and
/// no directory of the path is created through a symlink.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdEvidenceStore;

/// Creates `dir` one component at a time from its root; a component that exists must be a real
/// directory, never a symlink (never `create_dir_all`, which follows them).
fn make_dirs(dir: &Path) -> Result<(), String> {
    let mut current = std::path::PathBuf::new();
    for component in dir.components() {
        current.push(component);
        if matches!(component, Component::RootDir | Component::Prefix(_)) {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(format!(
                    "{}: is a symlink or not a directory",
                    current.display()
                ));
            }
            Err(_) => DirBuilder::new()
                .mode(0o755)
                .create(&current)
                .map_err(|e| format!("{}: {}", current.display(), e.kind()))?,
        }
    }
    Ok(())
}

impl EvidenceStore for StdEvidenceStore {
    fn exists(&self, dir: &Path) -> bool {
        fs::symlink_metadata(dir).is_ok()
    }

    fn write(&self, dir: &Path, file: &str, text: &str) -> Result<(), String> {
        make_dirs(dir).map_err(|e| format!("evidence: {e}"))?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(file))
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("evidence {file}: {}", e.kind()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code may panic
mod tests {
    use super::*;

    #[test]
    fn a_symlink_on_the_way_is_refused_and_nothing_is_written_through_it() {
        let root = tempfile::tempdir().unwrap();
        let real = fs::canonicalize(root.path()).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), real.join("out")).unwrap();
        let result = StdEvidenceStore.write(&real.join("out/scenario/head"), "a.txt", "x");
        assert!(result.unwrap_err().contains("symlink"));
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_is_never_overwritten() {
        // `--out` reaches the store already canonical, so the test's temporary directory is too.
        let root = tempfile::tempdir().unwrap();
        let real = fs::canonicalize(root.path()).unwrap();
        StdEvidenceStore.write(&real.join("a/b"), "f", "1").unwrap();
        assert!(StdEvidenceStore.write(&real.join("a/b"), "f", "2").is_err());
        assert_eq!(fs::read_to_string(real.join("a/b/f")).unwrap(), "1");
    }
}
