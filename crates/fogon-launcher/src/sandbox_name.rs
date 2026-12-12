//! The name of the microVM of a (workspace, agent, project) pair (D141).
//!
//! The names of a workspace and an agent are 1 to 32 characters of `a-z0-9-`; a project's is free
//! text. A plain join with `-` is ambiguous (`a-b` + `c` and `a` + `b-c` read the same), so the
//! name ends in a hash of the length-prefixed triple: the readable part tells a person which pair it
//! is, the hash tells the pairs apart. The name only has `a-z0-9-` and fits [`MAX_SANDBOX_NAME`].

use std::fmt::Write;

use sha2::{Digest, Sha256};

/// The longest sandbox name Fogón makes (the length of a DNS label, which every sandbox backend
/// takes).
pub const MAX_SANDBOX_NAME: usize = 63;

/// Hex characters of the hash in the name: 48 bits, so two of a thousand sandboxes share one about
/// once in 560 000 000 attempts; the pool also refuses a name held by another triple.
const HASH_CHARS: usize = 12;

/// The sandbox name of the triple under `prefix`: `<prefix><workspace>-<agent>-<project>-<hash>`,
/// the readable part cut when the whole would pass [`MAX_SANDBOX_NAME`].
#[must_use]
pub fn pair_sandbox_name(prefix: &str, workspace: &str, agent: &str, project: &str) -> String {
    let mut hasher = Sha256::new();
    for part in [workspace, agent, project] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    let hash = digest
        .iter()
        .take(HASH_CHARS / 2)
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    let slug = [workspace, agent, project]
        .iter()
        .map(|part| slug(part))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let room = MAX_SANDBOX_NAME.saturating_sub(prefix.len() + HASH_CHARS + 1);
    let slug: String = slug.chars().take(room).collect();
    format!("{prefix}{}-{hash}", slug.trim_end_matches('-'))
}

/// Lowercase letters and digits, every other run of characters one `-`.
fn slug(part: &str) -> String {
    let mut out = String::new();
    for c in part.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}
