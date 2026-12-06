//! Writes run records to the `--out` directory.

use std::path::PathBuf;

use fogon_core::evals::application::RecordSink;
use fogon_core::evals::domain::{RunRecord, relative_inside};

/// Stores each record as `<out>/<case>.<runner>.json`, atomically.
#[derive(Debug, Clone)]
pub struct FsRecordSink {
    out: PathBuf,
}

impl FsRecordSink {
    /// A sink that writes under `out`, creating it when needed.
    #[must_use]
    pub fn new(out: impl Into<PathBuf>) -> Self {
        Self { out: out.into() }
    }
}

impl RecordSink for FsRecordSink {
    fn store(&self, record: &RunRecord) -> Result<(), String> {
        let name = format!("{}.{}.json", record.case, record.inputs.runner);
        if !relative_inside(&name) || name.contains('/') {
            return Err(format!("{name:?} is not a record file name"));
        }
        let fail = |e: std::io::Error| format!("cannot write {}: {}", self.out.display(), e.kind());
        std::fs::create_dir_all(&self.out).map_err(fail)?;
        let mut text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
        text.push('\n');
        let tmp = self.out.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, text).map_err(fail)?;
        std::fs::rename(&tmp, self.out.join(&name)).map_err(fail)
    }
}
