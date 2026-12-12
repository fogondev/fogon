//! Where the `sbx` and `docker` programs are. A daemon the desktop app starts gets
//! `PATH=/usr/bin:/bin` (the app never trusts the environment), and these tools live where their
//! installers put them, so a bare name would not be found there. They are resolved to an absolute
//! path instead ([`TOOL_DIRS`]); the `PATH` of the processes Fogón starts is never widened.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use fogon_core::factory::domain::TOOL_DIRS;

/// The `sbx` program of this process: `$FOGON_SBX` when set, else the first executable `sbx` in an
/// absolute entry of `PATH`, else in [`TOOL_DIRS`], else the bare name (which then fails with
/// the usual "not available").
#[must_use]
pub fn sbx_program() -> String {
    program("sbx", "FOGON_SBX")
}

/// The `docker` program of this process, found like [`sbx_program`] (`$FOGON_DOCKER` first).
#[must_use]
pub fn docker_program() -> String {
    program("docker", "FOGON_DOCKER")
}

fn program(name: &str, var: &str) -> String {
    let fixed: Vec<PathBuf> = TOOL_DIRS.iter().map(PathBuf::from).collect();
    let path = std::env::var_os("PATH").unwrap_or_default();
    resolve(name, std::env::var_os(var), &path, &fixed)
}

fn resolve(name: &str, var: Option<OsString>, path: &OsStr, fixed: &[PathBuf]) -> String {
    if let Some(program) = var.filter(|value| !value.is_empty()) {
        return program.to_string_lossy().into_owned();
    }
    let on_path: Vec<PathBuf> = std::env::split_paths(path).collect();
    on_path
        .iter()
        .chain(fixed)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
        .map_or_else(
            || name.to_owned(),
            |found| found.to_string_lossy().into_owned(),
        )
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn sbx_in(dir: &Path, mode: u32) -> String {
        let path = dir.join("sbx");
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn the_variable_wins_when_set() {
        let dir = tempfile::tempdir().unwrap();
        sbx_in(dir.path(), 0o755);
        let path = dir.path().as_os_str().to_owned();
        let fixed = [dir.path().to_path_buf()];
        assert_eq!(
            resolve("sbx", Some("/custom/sbx".into()), &path, &fixed),
            "/custom/sbx"
        );
        // An empty variable counts as unset.
        assert_eq!(
            resolve("sbx", Some(OsString::new()), &path, &fixed),
            dir.path().join("sbx").to_str().unwrap()
        );
    }

    #[test]
    fn the_path_comes_before_the_fixed_directories() {
        let (on_path, fixed) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = sbx_in(on_path.path(), 0o755);
        sbx_in(fixed.path(), 0o755);
        let path = on_path.path().as_os_str().to_owned();
        assert_eq!(
            resolve("sbx", None, &path, &[fixed.path().to_path_buf()]),
            first
        );
    }

    #[test]
    fn a_minimal_path_still_finds_it_in_a_fixed_directory() {
        let fixed = tempfile::tempdir().unwrap();
        let found = sbx_in(fixed.path(), 0o755);
        let path = OsString::from("/usr/bin:/bin");
        assert_eq!(
            resolve("sbx", None, &path, &[fixed.path().to_path_buf()]),
            found
        );
    }

    #[test]
    fn relative_entries_and_files_that_cannot_run_are_skipped() {
        let (dir, fixed) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        sbx_in(dir.path(), 0o644);
        let found = sbx_in(fixed.path(), 0o755);
        let path = std::env::join_paths([dir.path(), Path::new("."), Path::new("bin")]).unwrap();
        assert_eq!(
            resolve("sbx", None, &path, &[fixed.path().to_path_buf()]),
            found
        );
    }

    #[test]
    fn without_one_the_bare_name_is_kept() {
        let empty = tempfile::tempdir().unwrap();
        let path = empty.path().as_os_str().to_owned();
        assert_eq!(
            resolve("sbx", None, &path, &[empty.path().to_path_buf()]),
            "sbx"
        );
    }
}
