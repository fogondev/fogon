//! Where the recipes of the runs live on the host (D85): `~/.fogon/run/recipes/<run id>.json`,
//! outside every sandbox so the agent cannot change them, kept after the run (they are small).
//! Errors name paths, never content.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use fogon_sandbox::recipe::sha256_hex;

use super::env_file::prepare_dir;

/// Where the recipes go: `<home>/.fogon/run/recipes`.
pub(crate) fn dir_of(home: &Path) -> PathBuf {
    home.join(".fogon").join("run").join("recipes")
}

/// Writes `<dir>/<id>.json` with mode 0600 inside a directory prepared like the env files' one
/// (0700, same owner as `home`, never a symlink). The text goes to a file created exclusively and
/// is then renamed over the final name, so a reader never sees half a recipe and a planted
/// symlink at the final name is replaced, never followed.
pub(crate) fn write(home: &Path, id: &str, body: &str) -> Result<PathBuf, String> {
    let dir = dir_of(home);
    prepare_dir(&dir, home)?;
    let path = dir.join(format!("{id}.json"));
    let tmp = dir.join(format!(".{id}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(path)
}

/// The file with the `policy.json` hash of each role's sandbox, written by `fogon sandbox up`.
fn hashes_path(home: &Path) -> PathBuf {
    home.join(".fogon")
        .join("sandbox")
        .join("policy-hashes.json")
}

/// The hash recorded for `role`; none when the file, the role or the hash is missing or unreadable.
pub(crate) fn policy_hash(home: &Path, role: &str) -> Option<String> {
    let text = fs::read_to_string(hashes_path(home)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get(role)?.as_str().map(str::to_owned)
}

/// Records the hash of the `policy.json` the sandbox of `role` was given.
pub(crate) fn record_policy(home: &Path, role: &str, policy: &[u8]) -> Result<(), String> {
    let path = hashes_path(home);
    let mut map: serde_json::Map<String, serde_json::Value> = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    map.insert(role.to_owned(), sha256_hex(policy).into());
    let text = serde_json::to_string_pretty(&map).map_err(|e| e.to_string())?;
    super::write_private(&path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_hash_is_read_back_per_role() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join(".fogon/sandbox")).unwrap();
        assert_eq!(policy_hash(home.path(), "qa"), None);
        record_policy(home.path(), "qa", b"abc").unwrap();
        record_policy(home.path(), "developer", b"x").unwrap();
        assert_eq!(
            policy_hash(home.path(), "qa").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert!(policy_hash(home.path(), "developer").is_some());
    }
}
