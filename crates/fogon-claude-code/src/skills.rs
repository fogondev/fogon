//! Installs the skill pack in Claude Code's native format: `<config dir>/skills/<name>/SKILL.md`,
//! where Claude Code finds skills on its own (D99).
//!
//! Fogón records the names it installed in `skills/.fogon-skills.json`. That record is how a later
//! install knows which skills are its own: it removes those that left the pack, and it never
//! touches, overwrites or removes a skill someone else put there. It follows no symlink.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{Skill, SkillError, SkillInstallReport, SkillInstaller};

const SKILLS_DIR: &str = "skills";
const RECORD: &str = ".fogon-skills.json";

/// The installer that writes to the local filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsSkillInstaller;

fn failed(path: &Path, why: impl std::fmt::Display) -> SkillError {
    SkillError::Install(format!("{}: {why}", path.display()))
}

/// What is at `path` without following a symlink; `None` when nothing is.
fn kind(path: &Path) -> Result<Option<fs::Metadata>, SkillError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(failed(path, "refusing to write through a symlink"))
        }
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed(path, error)),
    }
}

fn ensure_dir(path: &Path) -> Result<(), SkillError> {
    if let Some(meta) = kind(path)? {
        if !meta.is_dir() {
            return Err(failed(path, "must be a directory"));
        }
        return Ok(());
    }
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| failed(path, error))
}

fn write_atomic(path: &Path, content: &str) -> Result<(), SkillError> {
    let temp = path.with_file_name(format!(
        ".{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
    ));
    let _ = fs::remove_file(&temp);
    let write = || -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::set_permissions(&temp, Permissions::from_mode(0o600))?;
        fs::rename(&temp, path)
    };
    write().map_err(|error| {
        let _ = fs::remove_file(&temp);
        failed(path, error)
    })
}

/// The names the last install recorded; none when there is no record or it cannot be read.
fn recorded(skills_dir: &Path) -> Vec<String> {
    let path = skills_dir.join(RECORD);
    kind(&path)
        .ok()
        .flatten()
        .filter(fs::Metadata::is_file)
        .and_then(|_| fs::read(&path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// A name that is one plain path component, so it cannot point outside `skills/`.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl SkillInstaller for FsSkillInstaller {
    fn install(
        &self,
        config_dir: &Path,
        skills: &[Skill],
    ) -> Result<SkillInstallReport, SkillError> {
        if let Some(bad) = skills.iter().find(|skill| !plain_name(&skill.name)) {
            return Err(SkillError::Install(format!(
                "skill name is not a plain folder name: {}",
                bad.name
            )));
        }
        let skills_dir = config_dir.join(SKILLS_DIR);
        ensure_dir(config_dir)?;
        ensure_dir(&skills_dir)?;
        let before = recorded(&skills_dir);

        // Refuse before writing anything: a skill that is not Fogón's is never overwritten.
        let folders: Vec<PathBuf> = skills.iter().map(|s| skills_dir.join(&s.name)).collect();
        for (skill, folder) in skills.iter().zip(&folders) {
            if kind(folder)?.is_some() && !before.contains(&skill.name) {
                return Err(failed(
                    folder,
                    "a skill with this name exists that was not installed by Fogón",
                ));
            }
        }

        let mut report = SkillInstallReport::default();
        for (skill, folder) in skills.iter().zip(&folders) {
            ensure_dir(folder)?;
            let file = folder.join("SKILL.md");
            let same = kind(&file)?.is_some_and(|meta| meta.is_file())
                && fs::read_to_string(&file).is_ok_and(|text| text == skill.content);
            if !same {
                write_atomic(&file, &skill.content)?;
            }
            report.written.push(file);
        }

        for name in before
            .iter()
            .filter(|name| plain_name(name) && !skills.iter().any(|s| &s.name == *name))
        {
            let folder = skills_dir.join(name);
            if kind(&folder)?.is_some_and(|meta| meta.is_dir()) {
                fs::remove_dir_all(&folder).map_err(|error| failed(&folder, error))?;
                report.removed.push(folder);
            }
        }

        let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        let record = serde_json::to_string(&names).map_err(|e| failed(&skills_dir, e))?;
        write_atomic(&skills_dir.join(RECORD), &record)?;
        Ok(report)
    }
}
