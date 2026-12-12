//! Secrets of agents and projects (S6, D143): the names and scopes the orchestrator stores
//! ciphertext under. The core never sees a plaintext: encrypting and decrypting are adapters.

use std::collections::BTreeMap;
use std::fmt;

use super::agent::AgentName;
use super::error::DomainError;

/// The longest a secret's name may be: it becomes an environment variable of the run.
pub const MAX_SECRET_NAME_CHARS: usize = 64;
/// The most an armored ciphertext may weigh, in bytes (a value of a few KiB, one per recipient).
pub const MAX_CIPHERTEXT_BYTES: usize = 32 * 1024;
/// The most runtimes one secret is encrypted to.
pub const MAX_SECRET_RECIPIENTS: usize = 64;
/// The first line of every ciphertext the orchestrator takes: `age`'s armor. Anything else is
/// refused, so a plaintext value never reaches the store by mistake.
pub const AGE_ARMOR_HEADER: &str = "-----BEGIN AGE ENCRYPTED FILE-----";
/// Variables the orchestration owns: a secret never takes their place.
const RESERVED_PREFIX: &str = "FOGON_";

/// The name of a secret, which is the environment variable the run reads it from: letters, digits
/// and `_`, not starting with a digit, at most 64 characters, and never `FOGON_*`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SecretName(String);

impl SecretName {
    /// Checks a name.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] naming the rule it breaks.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let shape = (1..=MAX_SECRET_NAME_CHARS).contains(&text.len())
            && !text.starts_with(|c: char| c.is_ascii_digit())
            && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !shape {
            return Err(DomainError::Invalid(format!(
                "invalid secret name {}: it is 1 to {MAX_SECRET_NAME_CHARS} letters, digits or '_', not starting with a digit",
                crate::shared::domain::quote(text)
            )));
        }
        if text.to_ascii_uppercase().starts_with(RESERVED_PREFIX) {
            return Err(DomainError::Invalid(format!(
                "invalid secret name {}: {RESERVED_PREFIX}* is reserved for Fogón's own variables",
                crate::shared::domain::quote(text)
            )));
        }
        Ok(Self(text.to_owned()))
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a secret belongs to: an agent (every run of it) or a project (every run in it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SecretScope {
    /// An agent of the workspace.
    Agent(AgentName),
    /// A project, by name.
    Project(String),
}

impl SecretScope {
    /// Reads `agent:<name>` or `project:<name>`.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] for any other text or an invalid agent name.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        match text.split_once(':') {
            Some(("agent", name)) => Ok(Self::Agent(AgentName::new(name)?)),
            Some(("project", name)) if !name.is_empty() && name.len() <= 128 => {
                Ok(Self::Project(name.to_owned()))
            }
            _ => Err(DomainError::Invalid(format!(
                "invalid secret scope {}: it is agent:<name> or project:<name>",
                crate::shared::domain::quote(text)
            ))),
        }
    }
}

impl fmt::Display for SecretScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Agent(name) => write!(f, "agent:{name}"),
            Self::Project(name) => write!(f, "project:{name}"),
        }
    }
}

/// A secret as the lists show it: where it applies, what it is called and which runtimes hold a
/// ciphertext of it. Never a ciphertext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretSummary {
    /// What it belongs to.
    pub scope: SecretScope,
    /// Its name.
    pub name: SecretName,
    /// The names of the runtimes that can decrypt it, sorted.
    pub runtimes: Vec<String>,
    /// When it was first stored, Unix milliseconds.
    pub created_at: i64,
    /// When it was last written.
    pub updated_at: i64,
}

/// A secret of a run as one runtime gets it: its own ciphertext, or none when the secret was not
/// encrypted to that runtime.
#[derive(Clone, PartialEq, Eq)]
pub struct RunSecret {
    /// What it belongs to.
    pub scope: SecretScope,
    /// Its name.
    pub name: SecretName,
    /// The armored ciphertext for the asking runtime; `None` when there is none.
    pub ciphertext: Option<String>,
}

impl fmt::Debug for RunSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunSecret")
            .field("scope", &self.scope)
            .field("name", &self.name)
            .field("has_ciphertext", &self.ciphertext.is_some())
            .finish()
    }
}

/// Checks the ciphertexts of a write: each for a named runtime, armored by `age`, and not too big.
///
/// # Errors
/// [`DomainError::Invalid`] naming the first problem; a runtime that is named but whose text is
/// not a ciphertext never echoes the text.
pub fn check_ciphertexts(ciphertexts: &BTreeMap<String, String>) -> Result<(), DomainError> {
    if ciphertexts.is_empty() {
        return Err(DomainError::Invalid(
            "a secret needs a ciphertext for at least one runtime".to_owned(),
        ));
    }
    if ciphertexts.len() > MAX_SECRET_RECIPIENTS {
        return Err(DomainError::Invalid(format!(
            "a secret is encrypted to at most {MAX_SECRET_RECIPIENTS} runtimes"
        )));
    }
    for (runtime, text) in ciphertexts {
        if !text.starts_with(AGE_ARMOR_HEADER) || text.len() > MAX_CIPHERTEXT_BYTES {
            return Err(DomainError::Invalid(format!(
                "the value for runtime {runtime} is not an age ciphertext (armored, at most {MAX_CIPHERTEXT_BYTES} bytes): secrets are encrypted before they are sent"
            )));
        }
    }
    Ok(())
}
