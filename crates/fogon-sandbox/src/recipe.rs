//! The recipe of a run (D85): what produced it, so every metric can be cut by it. The shim's caller
//! writes it on the host before the turn starts; it never holds an environment value.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// The schema name of the file.
pub const SCHEMA: &str = "fogon.recipe/v1";

/// What produced one run.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    /// The Multica run id (`MULTICA_TASK_ID`), the file's name.
    pub run_id: String,
    /// The role whose sandbox ran the turn.
    pub role: String,
    /// When the turn started, RFC 3339 UTC.
    pub started_at: String,
    /// The commit the running `fogon` was built from, or `unknown`.
    pub fogon_commit: String,
    /// The version of the running `fogon`.
    pub fogon_version: String,
    /// SHA-256 of the whole `ROLE.md` the role is given; none when it cannot be found.
    pub role_md_sha256: Option<String>,
    /// SHA-256 of the `policy.json` installed in the role's sandbox; none when unknown.
    pub policy_sha256: Option<String>,
    /// The `--model` of `claude`'s arguments.
    pub model: Option<String>,
    /// The experiment switches in effect (none yet).
    pub toggles: Map<String, Value>,
}

impl Recipe {
    /// The file's text: a JSON object ending in a line break.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = json!({
            "schema": SCHEMA,
            "run_id": self.run_id,
            "role": self.role,
            "started_at": self.started_at,
            "fogon_commit": self.fogon_commit,
            "fogon_version": self.fogon_version,
            "role_md_sha256": self.role_md_sha256,
            "policy_sha256": self.policy_sha256,
            "model": self.model,
            "toggles": self.toggles,
        })
        .to_string();
        text.push('\n');
        text
    }
}

/// The `--model` of `claude`'s arguments (`--model X` or `--model=X`).
#[must_use]
pub fn model_of(args: &[String]) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--model" {
            return iter.next().cloned();
        }
        if let Some(value) = arg.strip_prefix("--model=") {
            return Some(value.to_owned());
        }
    }
    None
}

/// The id the recipe is filed under: the Multica run id, cleaned to name a file, else `p<pid>`.
#[must_use]
pub fn recipe_id(env: &BTreeMap<String, String>, pid: u32) -> String {
    let task: String = env.get("MULTICA_TASK_ID").map_or_else(String::new, |task| {
        task.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(64)
            .collect()
    });
    if task.is_empty() {
        format!("p{pid}")
    } else {
        task
    }
}

/// SHA-256 of `bytes`, in lowercase hex.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}
