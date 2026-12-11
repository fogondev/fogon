//! Writes run records to the `--out` directory.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use fogon_core::evals::application::RecordSink;
use fogon_core::evals::domain::{RunRecord, relative_inside};

/// Stores each record as `<out>/<case>.<runner>.json` (`<case>.<runner>.<n>.json` for a repeat), atomically. A record with a label (a real
/// run's side) is stored as `<out>/<case>.<label>.<n>.json`, `n` counting from 1 per case and
/// label in this sink, so the runs of both sides and every repeat keep their own file.
#[derive(Debug)]
pub struct FsRecordSink {
    out: PathBuf,
    counts: Mutex<BTreeMap<String, u32>>,
}

impl FsRecordSink {
    /// A sink that writes under `out`, creating it when needed.
    #[must_use]
    pub fn new(out: impl Into<PathBuf>) -> Self {
        Self {
            out: out.into(),
            counts: Mutex::default(),
        }
    }

    fn file_name(&self, record: &RunRecord) -> String {
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(label) = &record.label else {
            // Repeats of one case keep their own file: the first is `<case>.<runner>.json`, the
            // next ones `<case>.<runner>.<n>.json`.
            let seen = counts
                .entry(format!("{}.{}", record.case, record.inputs.runner))
                .or_default();
            *seen += 1;
            return if *seen == 1 {
                format!("{}.{}.json", record.case, record.inputs.runner)
            } else {
                format!("{}.{}.{seen}.json", record.case, record.inputs.runner)
            };
        };
        let seen = counts
            .entry(format!("{}.{label}", record.case))
            .or_default();
        *seen += 1;
        format!("{}.{label}.{seen}.json", record.case)
    }
}

impl FsRecordSink {
    /// Stores a judged copy as `<out>/<stem>.judged.json`, where `stem` is the file name of the
    /// input without its extension (never the record's own text, CISO N5). A name already used is
    /// refused, so two inputs never overwrite each other.
    ///
    /// # Errors
    /// A one-line reason when the name is unusable or taken, or the file cannot be written.
    pub fn store_judged(&self, stem: &str, record: &RunRecord) -> Result<(), String> {
        let name = format!("{stem}.judged.json");
        if self.out.join(&name).exists() {
            return Err(format!(
                "{name:?} is used twice: the inputs share a file name"
            ));
        }
        self.write(&name, record)
    }

    fn write(&self, name: &str, record: &RunRecord) -> Result<(), String> {
        if !relative_inside(name) || name.contains('/') {
            return Err(format!("{name:?} is not a record file name"));
        }
        let fail = |e: std::io::Error| format!("cannot write {}: {}", self.out.display(), e.kind());
        std::fs::create_dir_all(&self.out).map_err(fail)?;
        let mut text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
        text.push('\n');
        let tmp = self.out.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, text).map_err(fail)?;
        std::fs::rename(&tmp, self.out.join(name)).map_err(fail)
    }
}

impl RecordSink for FsRecordSink {
    fn store(&self, record: &RunRecord) -> Result<(), String> {
        self.write(&self.file_name(record), record)
    }
}
