use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use fogon_core::qa::application::EvidenceStore;

/// Evidence files under `--out`. A file that exists is never overwritten or written through.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdEvidenceStore;

impl EvidenceStore for StdEvidenceStore {
    fn exists(&self, dir: &Path) -> bool {
        fs::symlink_metadata(dir).is_ok()
    }

    fn write(&self, dir: &Path, file: &str, text: &str) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("evidence: {}", e.kind()))?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(file))
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("evidence {file}: {}", e.kind()))
    }
}
