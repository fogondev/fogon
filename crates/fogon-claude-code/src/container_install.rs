//! The eval container's installer (FOGO-84 R9): reads the station's permissions source that the host
//! wrote under `config/permissions-source/` and writes the files `ClaudeInstallRenderer::expected`
//! describes, byte for byte, so that the tamper check after the turn finds them unchanged (E9, N15).

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use fogon_core::factory::application::AgentPolicy;
use fogon_core::factory::domain::GitScope;
use serde::{Deserialize, Serialize};

use crate::install::rendered_files;
use crate::provider::CONTAINER_CONFIG_DIR;

/// The most of a source file read: a policy is a few kilobytes.
const MAX_SOURCE: u64 = 256 * 1024;

/// What the host writes as the permissions source: the agent's policy and every other input of the
/// render (the attribution flag).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    attribution: bool,
    station: String,
    write: Vec<String>,
    deny_write: Vec<String>,
    commands: Vec<String>,
    multica: Vec<String>,
    network: bool,
    git_scope: Option<String>,
    gh: Option<Vec<String>>,
    /// Written only when on (E-002), so the source of every other install is as it was.
    #[serde(default, skip_serializing_if = "is_off")]
    turn_meter: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_off(value: &bool) -> bool {
    !*value
}

impl Source {
    pub(crate) fn new(policy: &AgentPolicy, attribution: bool) -> Self {
        Self {
            attribution,
            station: policy.station.clone(),
            write: policy.write.clone(),
            deny_write: policy.deny_write.clone(),
            commands: policy.commands.clone(),
            multica: policy.multica.clone(),
            network: policy.network,
            git_scope: policy.git_scope.map(|s| s.as_str().to_owned()),
            gh: policy.gh.clone(),
            turn_meter: policy.turn_meter,
        }
    }

    pub(crate) fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    fn policy(self) -> Result<(AgentPolicy, bool), String> {
        let git_scope = match self.git_scope {
            None => None,
            Some(value) => Some(GitScope::parse(&value).map_err(|_| "unknown git_scope")?),
        };
        Ok((
            AgentPolicy {
                station: self.station,
                write: self.write,
                deny_write: self.deny_write,
                commands: self.commands,
                multica: self.multica,
                network: self.network,
                git_scope,
                gh: self.gh,
                turn_meter: self.turn_meter,
                limits: None,
            },
            self.attribution,
        ))
    }
}

/// A station id as a file name: no separator, no dot segment.
fn plain_station(station: &str) -> bool {
    !station.is_empty()
        && station
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The one regular, non-symlink file `<station>.json` of `dir` and the station it names.
///
/// # Errors
/// A one-line reason when the directory does not hold exactly one such file.
pub fn read_source(dir: &Path) -> Result<(String, String), String> {
    let missing = || "permissions source missing or ambiguous".to_owned();
    let mut found = None;
    for entry in fs::read_dir(dir).map_err(|_| missing())? {
        let entry = entry.map_err(|_| missing())?;
        let kind = entry.file_type().map_err(|_| missing())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let station = name.strip_suffix(".json").filter(|r| plain_station(r));
        if found.is_some() || !kind.is_file() || station.is_none() {
            return Err(missing());
        }
        found = Some((station.unwrap_or_default().to_owned(), entry.path()));
    }
    let (station, path) = found.ok_or_else(missing)?;
    let mut text = String::new();
    let file = fs::File::open(&path).map_err(|_| missing())?;
    std::io::Read::read_to_string(&mut std::io::Read::take(file, MAX_SOURCE), &mut text)
        .map_err(|_| missing())?;
    Ok((station, text))
}

/// Writes the files of `station` under `root` (the container's `/eval/config`, or a directory of a
/// test), rendered for the guard at `guard`.
///
/// # Errors
/// A one-line reason when the source is not valid, names another station, or a path of the install
/// is a symlink or the wrong kind.
pub fn install_from_source(
    station: &str,
    source: &str,
    guard: &str,
    root: &Path,
) -> Result<(), String> {
    let source: Source = serde_json::from_str(source).map_err(|_| "invalid permissions source")?;
    let (policy, attribution) = source.policy()?;
    if !plain_station(station) || policy.station != station {
        return Err("the permissions source names another station".to_owned());
    }
    for (relative, content) in rendered_files(&policy, guard, CONTAINER_CONFIG_DIR, attribution) {
        write_inside(root, &relative, &content)?;
    }
    Ok(())
}

/// Creates the directories of `relative` under `root` and writes the file, never through a symlink.
fn write_inside(root: &Path, relative: &str, content: &str) -> Result<(), String> {
    let fail = |what: &str| format!("cannot install {relative}: {what}");
    let mut here = root.to_path_buf();
    let parts: Vec<&str> = relative.split('/').collect();
    for dir in &parts[..parts.len() - 1] {
        here.push(dir);
        match fs::symlink_metadata(&here) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(fail("not a directory")),
            Err(_) => DirBuilder::new()
                .mode(0o700)
                .create(&here)
                .map_err(|e| fail(&format!("{:?}", e.kind())))?,
        }
    }
    let path = here.join(parts[parts.len() - 1]);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return Err(fail("not a regular file")),
        _ => {}
    }
    let temp = here.join(format!(".{}.tmp", parts[parts.len() - 1]));
    let _ = fs::remove_file(&temp);
    let write = || -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, &path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&temp);
        fail(&format!("{:?}", e.kind()))
    })
}
