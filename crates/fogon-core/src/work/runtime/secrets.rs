//! The secrets of one run, on the runtime (S6, D143). The orchestrator hands the runtime its own
//! ciphertexts; the runtime decrypts them with the key only it holds and passes the values to the
//! run in its environment (which the launchers carry in a private env file, never on a command
//! line), never in the prompt. Every value is redacted from what the run reports.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;

use super::link::{RuntimeLink, ToolCall, ToolReply};
use crate::work::application::{Completion, EventsAck, HeartbeatReply, RunTask, WorkError};
use crate::work::domain::{ClaimRequest, Run, RunEvent, RunId, RunSecret};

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

/// The secrets of the runs this runtime is driving, shared by the executor (which holds a run's
/// secrets while it runs) and the [`RedactingLink`] the tool gateway calls through, so that what
/// an agent sends through its tools is redacted before it leaves the runtime too.
#[derive(Clone, Default)]
pub struct InFlightSecrets(Arc<Mutex<HashMap<RunId, RunSecrets>>>);

impl std::fmt::Debug for InFlightSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InFlightSecrets").finish_non_exhaustive()
    }
}

impl InFlightSecrets {
    /// Holds `secrets` for `run` until the returned guard drops.
    pub(crate) fn hold(&self, run: &RunId, secrets: &RunSecrets) -> HeldSecrets {
        if !secrets.env.is_empty() {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(run.clone(), secrets.clone());
        }
        HeldSecrets {
            all: self.clone(),
            run: run.clone(),
        }
    }

    /// `text` with the secrets of `run` redacted; unchanged for a run that holds none.
    fn scrub(&self, run: &RunId, text: &str) -> String {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.get(run)
            .map_or_else(|| text.to_owned(), |secrets| secrets.scrub(text))
    }

    /// How many runs hold secrets now.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

/// A run's hold on its secrets: released when the run ends.
pub(crate) struct HeldSecrets {
    all: InFlightSecrets,
    run: RunId,
}

impl Drop for HeldSecrets {
    fn drop(&mut self) {
        self.all
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.run);
    }
}

/// A [`RuntimeLink`] that redacts the secrets of a run from the arguments of its tool calls before
/// they leave the runtime (S6): an agent that echoes a value in a result, a problem or a memory
/// note sends `[redacted:<name>]` instead. Everything else goes through unchanged.
pub struct RedactingLink {
    inner: Arc<dyn RuntimeLink>,
    secrets: InFlightSecrets,
}

impl RedactingLink {
    /// `inner`, redacting the secrets `secrets` holds.
    #[must_use]
    pub fn new(inner: Arc<dyn RuntimeLink>, secrets: InFlightSecrets) -> Self {
        Self { inner, secrets }
    }
}

#[async_trait]
impl RuntimeLink for RedactingLink {
    async fn claim(&self, request: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        self.inner.claim(request).await
    }

    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
        self.inner.heartbeat().await
    }

    async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
        self.inner.start(run).await
    }

    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
        self.inner.events(run, batch).await
    }

    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
        let call = ToolCall {
            tool: call.tool.clone(),
            arguments: self.secrets.scrub(run, &call.arguments),
        };
        self.inner.tool(run, &call).await
    }

    async fn secrets(&self, run: &RunId) -> Result<Vec<RunSecret>, WorkError> {
        self.inner.secrets(run).await
    }

    async fn complete(&self, run: &RunId, completion: Completion) -> Result<Run, WorkError> {
        self.inner.complete(run, completion).await
    }
}
