//! The connection file `~/.fogon/fogond.json`: how the desktop app finds the running daemon, and
//! the per-start token that is the human's local session (ADR 0015).
//!
//! The token is staged in `~/.fogon/fogond/`, never next to the file: that directory is in every
//! role's sandbox `denyRead`, so the temp file is hidden from roles too (CISO N3 of FOGO-139).

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fogon_core::shared::domain::format_rfc3339;
use serde::Serialize;
use tokio::net::TcpStream;

/// The schema name written in the file.
const SCHEMA: &str = "fogon.daemon/v1";

/// What the file holds.
#[derive(Debug, Serialize)]
pub(crate) struct Connection {
    schema: &'static str,
    pub(crate) url: String,
    pub(crate) token: String,
    pid: u32,
    exe: String,
    pub(crate) started_at: String,
}

impl Connection {
    /// A connection for `port` with a fresh token.
    pub(crate) fn new(port: u16) -> Result<Self, String> {
        let mut bytes = [0_u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| "cannot draw a random token".to_owned())?;
        let exe = std::env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(|error| format!("cannot find the path of this program: {error}"))?;
        Ok(Self {
            schema: SCHEMA,
            url: format!("http://127.0.0.1:{port}"),
            token: bytes.iter().fold(String::new(), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            }),
            pid: std::process::id(),
            exe: exe.to_string_lossy().into_owned(),
            started_at: rfc3339(SystemTime::now()),
        })
    }

    /// Writes the file under `home/.fogon`, replacing a stale one atomically.
    ///
    /// # Errors
    ///
    /// One line: another daemon answers at the file's URL, or the directory is not private to the
    /// user, or the file cannot be written.
    pub(crate) async fn publish(&self, home: &Path) -> Result<PathBuf, String> {
        let dir = home.join(".fogon");
        prepare_dir(&dir)?;
        let path = dir.join("fogond.json");
        if let Some(url) = running_at(&path).await {
            return Err(format!("fogond is already running at {url}"));
        }
        let staging = dir.join("fogond");
        prepare_staging(&staging)?;
        let temp = staging.join(format!("fogond.json.{}.tmp", std::process::id()));
        match fs::remove_file(&temp) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot write {}: {error}", path.display())),
        }
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        let result = write_private(&temp, &text)
            .and_then(|()| check_owner(&dir, &temp))
            .and_then(|()| check_owner(&staging, &temp))
            .and_then(|()| fs::rename(&temp, &path).map_err(|e| e.to_string()));
        if let Err(error) = result {
            let _ = fs::remove_file(&temp);
            return Err(format!("cannot write {}: {error}", path.display()));
        }
        Ok(path)
    }
}

/// Removes the file at `path` when it still holds `token` (a newer daemon may have replaced it).
pub(crate) fn remove(path: &Path, token: &str) {
    let ours = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|value| value["token"] == token);
    if ours {
        let _ = fs::remove_file(path);
    }
}

/// Creates `dir` with mode `0700`, or checks that it is a directory closed to group and others.
fn prepare_dir(dir: &Path) -> Result<(), String> {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() && meta.mode() & 0o022 == 0 => Ok(()),
        Ok(_) => Err(format!(
            "{} must be a directory that group and others cannot write",
            dir.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display())),
        Err(error) => Err(format!("cannot read {}: {error}", dir.display())),
    }
}

/// Creates the staging directory with mode `0700`, or checks that it is a real directory (not a
/// link) closed to group and others.
fn prepare_staging(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && meta.mode() & 0o022 == 0 => Ok(()),
        Ok(_) => Err(format!(
            "{} must be a directory that group and others cannot write",
            dir.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display())),
        Err(error) => Err(format!("cannot read {}: {error}", dir.display())),
    }
}

/// A file made by this process is owned by its user: the directory must have the same owner.
fn check_owner(dir: &Path, made_by_us: &Path) -> Result<(), String> {
    let owner = |path: &Path| {
        fs::metadata(path)
            .map(|m| m.uid())
            .map_err(|e| e.to_string())
    };
    if owner(dir)? == owner(made_by_us)? {
        Ok(())
    } else {
        Err("the directory is not owned by the user".to_owned())
    }
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

/// The URL of a file whose daemon accepts a TCP connection within 500 ms.
async fn running_at(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let url = serde_json::from_str::<serde_json::Value>(&text)
        .ok()?
        .get("url")?
        .as_str()?
        .to_owned();
    let address = url.strip_prefix("http://")?;
    let connect = TcpStream::connect(address.to_owned());
    matches!(
        tokio::time::timeout(Duration::from_millis(500), connect).await,
        Ok(Ok(_))
    )
    .then_some(url)
}

/// `time` as RFC 3339 in UTC, to the second.
fn rfc3339(time: SystemTime) -> String {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(0));
    format_rfc3339(millis).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

    use super::*;

    #[tokio::test]
    async fn a_leftover_temp_file_does_not_stop_the_start() {
        let home = tempfile::tempdir().unwrap();
        let staging = home.path().join(".fogon/fogond");
        fs::create_dir_all(&staging).unwrap();
        let leftover = staging.join(format!("fogond.json.{}.tmp", std::process::id()));
        fs::write(&leftover, "old").unwrap();
        let connection = Connection::new(1).unwrap();
        let path = connection.publish(home.path()).await.unwrap();
        assert!(!leftover.exists());
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains(&connection.token)
        );
    }
}
