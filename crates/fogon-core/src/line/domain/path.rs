//! Which paths of a tool call a line may show (CISO N1 to N4 of FOGO-92).
//!
//! The rule is a pure function of two strings: nothing here touches the disk, follows a symlink or
//! resolves a `..` (an agent's text never makes the daemon read a file).

use super::summarizer::MAX_FIELD_BYTES;
use crate::shared::domain::scrub;

/// The longest relative path a line shows.
const MAX_PATH: usize = 160;
/// The longest work directory that counts as known.
const MAX_WORK_DIR: usize = 512;
/// A work directory has at least this many segments: `/Users/<name>` and above are never one.
const MIN_WORK_DIR_SEGMENTS: usize = 3;
/// A run of opaque segments this long (without the `/`) may be a secret split by `/`.
const OPAQUE_RUN: usize = 16;

/// FOGO-85's deny-list of file names that usually hold secrets, compared in lowercase.
const DENIED_PREFIXES: [&str; 5] = [".env", "id_", "credentials", "secrets", "keychain"];
const DENIED_SUFFIXES: [&str; 3] = [".pem", ".key", ".p12"];
const DENIED_NAMES: [&str; 8] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".netrc",
    ".npmrc",
    ".pypirc",
    "fogond.json",
    ".claude",
];

/// A path that passed the rule. It is the only value a line template accepts in a place where a
/// `/` may appear (FOGO-92 invariant N2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownPath(String);

impl ShownPath {
    /// The path, relative to the run's work directory.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The path to show for `raw` (a tool input, already cut to 256 bytes by the adapter) when the run
/// works in `work_dir`; `None` when the line must say `a file`.
///
/// Absolute paths must lie inside the work directory and are shown relative to it. Any path is
/// refused when the work directory is unknown or degenerate.
#[must_use]
pub fn shown_path(raw: &str, was_cut: bool, work_dir: Option<&str>) -> Option<ShownPath> {
    let work_dir = work_dir.filter(|dir| usable_work_dir(dir))?;
    if was_cut || raw.len() > MAX_FIELD_BYTES {
        return None;
    }
    let relative = if raw.starts_with('/') {
        raw.strip_prefix(work_dir)?.strip_prefix('/')?
    } else {
        raw
    };
    relative_ok(relative).then(|| ShownPath(relative.to_owned()))
}

/// Whether `dir` can be trusted as the root of what a line shows (CISO N4).
fn usable_work_dir(dir: &str) -> bool {
    if !dir.starts_with('/') || dir.ends_with('/') || dir.len() > MAX_WORK_DIR {
        return false;
    }
    let segments: Vec<&str> = dir[1..].split('/').collect();
    segments.len() >= MIN_WORK_DIR_SEGMENTS
        && segments
            .iter()
            .all(|segment| !matches!(*segment, "" | "." | ".."))
}

fn relative_ok(relative: &str) -> bool {
    let plain = !relative.is_empty()
        && relative.len() <= MAX_PATH
        && relative
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'));
    if !plain {
        return false;
    }
    let mut opaque = 0;
    for segment in relative.split('/') {
        if matches!(segment, "" | "." | "..") || denied(segment) || scrub(segment) != segment {
            return false;
        }
        if is_opaque(segment) {
            opaque += segment.len();
            if opaque >= OPAQUE_RUN {
                return false;
            }
        } else {
            opaque = 0;
        }
    }
    true
}

/// A segment of base64 or base64url look: only `[A-Za-z0-9_-]`, with a digit or a capital after its
/// first character. `crates`, `fogon-core` and `src` are not; `UserProfile` and `K7MDENG` are.
fn is_opaque(segment: &str) -> bool {
    segment
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        && segment
            .bytes()
            .enumerate()
            .any(|(at, b)| b.is_ascii_digit() || (at > 0 && b.is_ascii_uppercase()))
}

/// FOGO-85's deny-list of file names that usually hold secrets.
fn denied(segment: &str) -> bool {
    let name = segment.to_ascii_lowercase();
    DENIED_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || DENIED_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
        || DENIED_NAMES.contains(&name.as_str())
}
