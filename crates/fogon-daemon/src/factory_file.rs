//! The one way `fogond` changes `factory.yaml`: parse into a draft, change it, render it with
//! `fogon-yaml`'s canonical writer, parse the result again and compare, keep the previous file as
//! `factory.yaml.<RFC3339>.bak` (mode `0600`) and replace the file atomically. Comments are not
//! kept (the renderer's canonical form). A change that leaves the draft as it was writes nothing.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use fogon_core::factory::domain::FactoryDraft;
use fogon_core::shared::domain::format_rfc3339;
use fogon_yaml::{MAX_FILE_BYTES, parse_factory, render_factory};

/// Why the file could not be changed. Nothing about the file's content is carried.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EditError {
    /// The file cannot be read, is not a regular file, is too large or does not parse.
    Unreadable,
    /// The change was refused (the text is one of ours).
    Refused(&'static str),
    /// The result did not read back as the draft, or a write failed. The file is as it was.
    Write,
}

/// The file's text, when it is a regular file of at most [`MAX_FILE_BYTES`] and valid UTF-8.
fn read(path: &Path) -> Result<(String, fs::Permissions), EditError> {
    let meta = fs::symlink_metadata(path).map_err(|_| EditError::Unreadable)?;
    if !meta.is_file() {
        return Err(EditError::Unreadable);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| EditError::Unreadable)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(EditError::Unreadable);
    }
    let text = String::from_utf8(bytes).map_err(|_| EditError::Unreadable)?;
    Ok((text, meta.permissions()))
}

/// A new file next to `path` that nothing else has: `<name>.<RFC3339>.bak`, then `.1`, `.2`, ...
fn backup(path: &Path, text: &str, now_ms: i64) -> Result<PathBuf, EditError> {
    let stamp = format_rfc3339(now_ms).ok_or(EditError::Write)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(EditError::Write)?;
    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!(".{attempt}")
        };
        let target = path.with_file_name(format!("{name}.{stamp}.bak{suffix}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)
        {
            Ok(mut file) => {
                file.write_all(text.as_bytes())
                    .and_then(|()| file.sync_all())
                    .map_err(|_| EditError::Write)?;
                return Ok(target);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(EditError::Write),
        }
    }
    Err(EditError::Write)
}

/// Writes `text` to a temporary file next to `path` with `permissions` and renames it over `path`.
fn replace(path: &Path, text: &str, permissions: &fs::Permissions) -> Result<(), EditError> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(EditError::Write)?;
    let temp = path.with_file_name(format!(".{name}.tmp"));
    let _ = fs::remove_file(&temp);
    let write = || -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::set_permissions(
            &temp,
            fs::Permissions::from_mode(permissions.mode() & 0o777),
        )?;
        fs::rename(&temp, path)
    };
    write().map_err(|_| {
        let _ = fs::remove_file(&temp);
        EditError::Write
    })
}

/// Applies `change` to the draft of the file at `path`. Returns what `change` returned and
/// whether the file was rewritten (`false` when the draft did not change).
pub(crate) fn edit<T>(
    path: &Path,
    now_ms: i64,
    change: impl FnOnce(&mut FactoryDraft) -> Result<T, &'static str>,
) -> Result<(T, bool), EditError> {
    let (text, permissions) = read(path)?;
    let location = path.display().to_string();
    let before = parse_factory(&location, &text).map_err(|_| EditError::Unreadable)?;
    let mut draft = before.clone();
    let result = change(&mut draft).map_err(EditError::Refused)?;
    if draft == before {
        return Ok((result, false));
    }
    let rendered = render_factory(&draft);
    let back = parse_factory(&location, &rendered).map_err(|_| EditError::Write)?;
    if back != draft {
        return Err(EditError::Write);
    }
    backup(path, &text, now_ms)?;
    replace(path, &rendered, &permissions)?;
    Ok((result, true))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod tests {
    use super::*;
    use fogon_core::factory::domain::AllowDraft;

    const FACTORY: &str = "orchestrator:
  type: multica
  url: https://multica.example.invalid
  token: ${MULTICA_API_TOKEN}
  workspace: fogondev
providers: [claude-code]
runtimes:
  - name: local
    type: host
    machine: mac-mini
agents:
  - name: developer
    role: developer
    provider: claude-code
    runtime: local
    personality: keep me
  - name: ciso
    role: ciso
    provider: claude-code
    runtime: local
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    team: [developer, ciso]
";

    fn add_pnpm(draft: &mut FactoryDraft) -> Result<(), &'static str> {
        let agent = draft
            .agents
            .iter_mut()
            .find(|a| a.name == "developer")
            .ok_or("no agent")?;
        agent.allow.push(AllowDraft {
            command: Some("pnpm".to_owned()),
            multica: None,
        });
        Ok(())
    }

    #[test]
    fn a_symlinked_factory_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.yaml");
        fs::write(&real, FACTORY).unwrap();
        let link = dir.path().join("factory.yaml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(edit(&link, 0, add_pnpm), Err(EditError::Unreadable));
        assert_eq!(fs::read_to_string(&real).unwrap(), FACTORY);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn an_allow_keeps_a_private_backup_and_changes_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("factory.yaml");
        fs::write(&path, FACTORY).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let ((), wrote) = edit(&path, 1_700_000_000_000, add_pnpm).unwrap();
        assert!(wrote);
        let backups: Vec<PathBuf> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "bak"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), FACTORY);
        assert_eq!(
            fs::metadata(&backups[0]).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let before = parse_factory("a", FACTORY).unwrap();
        let mut after = parse_factory("b", &fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after.agents[0].allow.len(), 1);
        after.agents[0].allow.clear();
        assert_eq!(after, before, "agents, keys and projects are unchanged");
    }
}
