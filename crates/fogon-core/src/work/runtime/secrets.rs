//! The secrets of one run, on the runtime (S6, D143). The orchestrator hands the runtime its own
//! ciphertexts; the runtime decrypts them with the key only it holds and passes the values to the
//! run in its environment (which the launchers carry in a private env file, never on a command
//! line), never in the prompt. Every value is redacted from what the run reports.

use std::collections::BTreeMap;

use super::link::RuntimeLink;
use crate::work::application::RunTask;
use crate::work::domain::RunSecret;

/// Decrypts what a client encrypted to this runtime. The core has no crypto: the adapter holds
/// the runtime's private key.
pub trait SecretOpener: Send + Sync {
    /// The plaintext of one armored ciphertext.
    ///
    /// # Errors
    /// A message without the ciphertext or any key material when this runtime's key cannot open it.
    fn open(&self, ciphertext: &str) -> Result<String, String>;
}

/// The decrypted secrets of a run: the variables it gets and what to redact.
#[derive(Clone, Default)]
pub(crate) struct RunSecrets {
    /// Name to value: added to the invocation's environment.
    pub(crate) env: BTreeMap<String, String>,
    /// Text to replace and what replaces it, the longest first.
    redactions: Vec<(String, String)>,
}

impl std::fmt::Debug for RunSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunSecrets")
            .field("names", &self.env.keys().collect::<Vec<_>>())
            .finish_non_exhaustive() // the values and their spellings are never shown
    }
}

impl RunSecrets {
    fn new(env: BTreeMap<String, String>) -> Self {
        let mut redactions = Vec::new();
        for (name, value) in &env {
            if value.is_empty() {
                continue;
            }
            let mark = format!("[redacted:{name}]");
            // A JSON payload carries the value escaped: redact that spelling too.
            let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
            if escaped != *value {
                redactions.push((escaped, mark.clone()));
            }
            redactions.push((value.clone(), mark));
        }
        redactions.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        Self { env, redactions }
    }

    /// `text` with every secret value replaced by `[redacted:<name>]`.
    pub(crate) fn scrub(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (value, mark) in &self.redactions {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), mark);
            }
        }
        out
    }
}

/// The secrets of a claimed run, decrypted. A run whose agent and project have none gets an empty
/// set at the cost of one call.
///
/// # Errors
/// A failure code and a message naming the secrets and the runtime: a secret that was not
/// encrypted to this runtime, a runtime with no key, a key that cannot open one.
pub(crate) async fn load(
    link: &dyn RuntimeLink,
    opener: Option<&dyn SecretOpener>,
    task: &RunTask,
) -> Result<RunSecrets, (&'static str, String)> {
    let runtime = task.lease.runtime.as_str();
    let secrets: Vec<RunSecret> = link.secrets(&task.run.id).await.map_err(|error| {
        (
            "secrets_failed",
            format!("cannot read the run's secrets: {error}"),
        )
    })?;
    if secrets.is_empty() {
        return Ok(RunSecrets::default());
    }
    let missing: Vec<String> = secrets
        .iter()
        .filter(|secret| secret.ciphertext.is_none())
        .map(|secret| format!("{} ({})", secret.name, secret.scope))
        .collect();
    if !missing.is_empty() {
        return Err((
            "secret_missing",
            format!(
                "the secret {} is not encrypted to runtime {runtime}: set it again choosing this runtime (`fogon secret set <name> --runtime {runtime}`)",
                missing.join(", ")
            ),
        ));
    }
    let Some(opener) = opener else {
        let names: Vec<String> = secrets.iter().map(|s| s.name.to_string()).collect();
        return Err((
            "secret_key_missing",
            format!(
                "runtime {runtime} has no secrets key, so it cannot read {}: run `fogon runtime key` on it and set the secret again",
                names.join(", ")
            ),
        ));
    };
    let mut env = BTreeMap::new();
    for secret in &secrets {
        let Some(ciphertext) = &secret.ciphertext else {
            continue;
        };
        match opener.open(ciphertext) {
            Ok(value) => {
                env.insert(secret.name.to_string(), value);
            }
            Err(reason) => {
                return Err((
                    "secret_undecryptable",
                    format!(
                        "runtime {runtime} cannot decrypt the secret {} ({}): {reason}; set it again",
                        secret.name, secret.scope
                    ),
                ));
            }
        }
    }
    Ok(RunSecrets::new(env))
}
