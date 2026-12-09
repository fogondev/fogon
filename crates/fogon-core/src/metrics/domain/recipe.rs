//! The recipe of a run (D85): what produced it. Two keys cut every metric by it: the role recipe
//! (one role's inputs) and the brigade recipe (what the whole brigade was running).

/// The most text a toggles object may take.
const MAX_TOGGLES: usize = 4096;
/// What a run without a recipe is called wherever recipes group or name something.
pub const UNKNOWN_RECIPE: &str = "unknown";

/// Why a recipe is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the recipe's {what} is not valid")]
pub struct InvalidRecipe {
    /// Which field.
    pub what: &'static str,
}

/// What produced one run, as its recipe file says. Every field is checked, so what the state
/// keeps and prints is short printable text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// The role whose sandbox ran the turn.
    pub role: String,
    /// The commit the running `fogon` was built from, or `unknown`.
    pub fogon_commit: String,
    /// SHA-256 of the `ROLE.md` the role was given, when known.
    pub role_md_sha256: Option<String>,
    /// SHA-256 of the `policy.json` of the role's sandbox, when known.
    pub policy_sha256: Option<String>,
    /// The model the turn was asked for, when known.
    pub model: Option<String>,
    /// The experiment switches in effect: a canonical JSON object (sorted keys, no spaces).
    pub toggles: String,
}

fn graphic(value: &str, max: usize, what: &'static str) -> Result<(), InvalidRecipe> {
    if !value.is_empty() && value.len() <= max && value.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(InvalidRecipe { what })
    }
}

fn hash(value: Option<&str>, what: &'static str) -> Result<(), InvalidRecipe> {
    match value {
        Some(v) if v.len() != 64 || !v.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => {
            Err(InvalidRecipe { what })
        }
        _ => Ok(()),
    }
}

/// FNV-1a over length-prefixed fields: stable across builds and platforms, unlike the standard
/// library's hasher. It names a group; it is not a security hash.
fn short_hash(fields: &[&str]) -> String {
    let mut state: u64 = 0xcbf2_9ce4_8422_2325;
    let mut put = |byte: u8| {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for field in fields {
        for byte in (field.len() as u64).to_le_bytes() {
            put(byte);
        }
        for byte in field.bytes() {
            put(byte);
        }
    }
    format!("{state:016x}")
}

impl Recipe {
    /// Checks every field.
    /// The hashes are `(ROLE.md, policy.json)`.
    ///
    /// # Errors
    /// [`InvalidRecipe`] naming the first field that is not valid: a role of 1-64 characters of
    /// `a-z`, `0-9` and `-`; a commit, model of printable ASCII without spaces (at most 64 and 128
    /// characters); hashes of 64 lowercase hex digits; toggles of at most 4096 characters
    /// without control characters.
    pub fn new(
        role: &str,
        fogon_commit: &str,
        (role_md_sha256, policy_sha256): (Option<&str>, Option<&str>),
        model: Option<&str>,
        toggles: &str,
    ) -> Result<Self, InvalidRecipe> {
        let role_ok = !role.is_empty()
            && role.len() <= 64
            && role
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !role_ok {
            return Err(InvalidRecipe { what: "role" });
        }
        graphic(fogon_commit, 64, "commit")?;
        hash(role_md_sha256, "ROLE.md hash")?;
        hash(policy_sha256, "policy hash")?;
        if let Some(model) = model {
            graphic(model, 128, "model")?;
        }
        if toggles.len() > MAX_TOGGLES || toggles.chars().any(char::is_control) {
            return Err(InvalidRecipe { what: "toggles" });
        }
        Ok(Self {
            role: role.to_owned(),
            fogon_commit: fogon_commit.to_owned(),
            role_md_sha256: role_md_sha256.map(str::to_owned),
            policy_sha256: policy_sha256.map(str::to_owned),
            model: model.map(str::to_owned),
            toggles: toggles.to_owned(),
        })
    }

    /// The key of one role's recipe: its role, commit, `ROLE.md`, policy, model and toggles.
    #[must_use]
    pub fn role_recipe(&self) -> String {
        short_hash(&[
            &self.role,
            &self.fogon_commit,
            self.role_md_sha256.as_deref().unwrap_or("-"),
            self.policy_sha256.as_deref().unwrap_or("-"),
            self.model.as_deref().unwrap_or("-"),
            &self.toggles,
        ])
    }

    /// The key of the brigade's recipe: the commit and the toggles.
    #[must_use]
    pub fn brigade_recipe(&self) -> String {
        short_hash(&[&self.fogon_commit, &self.toggles])
    }
}

/// A recipe as the state keeps it, with the run it belongs to and its two keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRecipe {
    /// The run (the orchestrator's run ID).
    pub run: crate::factory::domain::RemoteId,
    /// The recipe.
    pub recipe: Recipe,
    /// Its role key.
    pub role_recipe: String,
    /// Its brigade key.
    pub brigade_recipe: String,
}

#[cfg(test)]
#[path = "recipe_tests.rs"]
mod tests;
