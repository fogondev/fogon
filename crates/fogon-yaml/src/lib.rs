//! YAML adapter: reads `factory.yaml` and implements the [`FactorySource`] port.
//!
//! The file is treated as untrusted text: size-capped, regular files only, strict UTF-8, one
//! document, bounded alias expansion and nesting, no duplicate keys, no unknown fields, no YAML
//! tags turned into types. Error messages never contain a value from the file, only its location,
//! the kind of problem and key names (escaped and truncated).

mod agent_templates;
pub mod atomic;
mod chat;
mod declared;
mod dto;
mod errors;
mod folders;
mod guardrails;
mod render;
mod skills;
mod templates;

pub use agent_templates::{EmbeddedAgentTemplates, parse_agent_template};
pub use chat::{MAX_BLOCK_BYTES, Unreadable, read_header};
pub use declared::{parse_declared, render_declared};
pub use folders::{DiskFiles, DiskFolders, DiskProbe, FolderEntry, parse_project, render_project};
pub use render::render_factory;
pub use skills::EmbeddedSkillPack;
pub use templates::PROJECT_TEMPLATES;

use std::io::Read;
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{FactorySource, FactorySourceError};
use fogon_core::factory::domain::FactoryDraft;
use serde_saphyr::options::DuplicateKeyPolicy;
use serde_saphyr::{Budget, Options};

/// Largest file accepted, in bytes.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

/// A `factory.yaml` on disk.
#[derive(Debug, Clone)]
pub struct YamlFactoryFile {
    path: PathBuf,
}

impl YamlFactoryFile {
    /// A source that reads `path` when [`FactorySource::load`] is called.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The path, as given.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn location(&self) -> String {
        self.path.display().to_string()
    }

    fn read(&self) -> Result<Vec<u8>, FactorySourceError> {
        let location = self.location();
        let unreadable = |reason: &str| FactorySourceError::Unreadable {
            location: location.clone(),
            reason: reason.to_owned(),
        };
        let io_error = |error: &std::io::Error| match error.kind() {
            std::io::ErrorKind::NotFound => FactorySourceError::NotFound {
                location: location.clone(),
            },
            kind => unreadable(&kind.to_string()),
        };
        let metadata = std::fs::metadata(&self.path).map_err(|error| io_error(&error))?;
        if !metadata.is_file() {
            return Err(unreadable("not a regular file"));
        }
        let file = std::fs::File::open(&self.path).map_err(|error| io_error(&error))?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| io_error(&error))?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(FactorySourceError::TooLarge {
                location,
                limit: MAX_FILE_BYTES,
            });
        }
        Ok(bytes)
    }
}

impl FactorySource for YamlFactoryFile {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        let bytes = self.read()?;
        // Strict UTF-8 on the capped bytes: the library's reader and encoding detection are not
        // used, so UTF-16 and friends are rejected instead of transcoded.
        let text = std::str::from_utf8(&bytes).map_err(|_| FactorySourceError::Malformed {
            location: self.location(),
            line: None,
            column: None,
            message: "the file is not valid UTF-8".to_owned(),
        })?;
        parse_factory(&self.location(), text)
    }
}

/// Parses the text of a `factory.yaml`; `location` only names it in errors.
///
/// # Errors
/// [`FactorySourceError::Malformed`] when the text is not a valid file of the format.
pub fn parse_factory(location: &str, text: &str) -> Result<FactoryDraft, FactorySourceError> {
    // Every section is optional now, so an empty file would load; it is almost surely a mistake.
    if text
        .lines()
        .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
    {
        return Err(FactorySourceError::Malformed {
            location: location.to_owned(),
            line: None,
            column: None,
            message: "the document is empty or ends unexpectedly".to_owned(),
        });
    }
    let dto: dto::FileDto = serde_saphyr::from_str_with_options(text, options())
        .map_err(|error| errors::map(location, &error))?;
    Ok(dto.into_draft())
}

/// Parser settings, explicit rather than inherited from defaults.
fn options() -> Options {
    let mut budget = Budget::default();
    budget.max_events = 100_000;
    budget.max_aliases = 100;
    budget.max_anchors = 100;
    budget.max_depth = 32;
    budget.max_documents = 1;
    budget.max_nodes = 50_000;
    budget.max_total_scalar_bytes = MAX_FILE_BYTES;
    budget.flow_nesting_limit = 32;

    let mut options = Options::default();
    options.budget = Some(budget);
    options.duplicate_keys = DuplicateKeyPolicy::Error;
    options.merge_keys = serde_saphyr::options::MergeKeyPolicy::Error;
    options.reject_unsupported_tags = true;
    options.reject_tagged_field_names = true;
    options.with_snippet = false;
    options.alias_limits.max_total_replayed_events = 1_000;
    options.alias_limits.max_replay_stack_depth = 8;
    options.alias_limits.max_alias_expansions_per_anchor = 100;
    options
}
