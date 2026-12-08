//! [`EvidenceProvider`] from the gate verdicts in an issue's thread.

use std::collections::HashMap;

use async_trait::async_trait;
use brasa_core::application::ports::{EvidenceError, EvidenceProvider};
use brasa_core::domain::{Outcome, OutcomeId, OutcomeKind, TaskId, Timestamp};
use fogon_core::evals::domain::MessageHeader;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::IssueThreads;
use fogon_core::workflow::domain::{AuthorKind, IssueThread};

use crate::host::names;
use crate::run::Runs;

/// The role whose agents decide each gate (`roles/*/ROLE.md`). A verdict on any other gate,
/// or by an agent of another role, is not an outcome.
const GATES: &[(&str, &str)] = &[
    ("design_review", "ciso"),
    ("security_review", "ciso"),
    ("integration", "devops"),
    ("qa", "qa"),
];

/// Outcomes of the current run's issue: the verdict comments of its gates, each checked
/// against who wrote it. Anyone can write a verdict block; only the gate's own agent decides.
pub struct GateEvidence {
    runs: Runs,
}

impl GateEvidence {
    /// Reads the outcomes of the runs `runs` gives.
    #[must_use]
    pub fn new(runs: Runs) -> Self {
        Self { runs }
    }
}

#[async_trait]
impl EvidenceProvider for GateEvidence {
    async fn outcomes(&self, task: &TaskId) -> Result<Vec<Outcome>, EvidenceError> {
        let (issue, threads) = self.runs.issue().await.map_err(EvidenceError)?;
        if !names(task.as_str(), &issue.key) {
            return Err(EvidenceError(format!(
                "this run can only read the outcomes of {}",
                issue.key
            )));
        }
        let thread = threads
            .thread(&issue.id)
            .await
            .map_err(|e| EvidenceError(format!("the run's issue cannot be read: {e}")))?;
        verdicts(&thread, task, threads.as_ref())
            .await
            .map_err(EvidenceError)
    }
}

/// The verdicts of `thread` as outcomes of `task`, numbered per gate in thread order
/// (`<KEY>:<gate>:<n>`).
///
/// # Errors
/// When an author's role cannot be read.
pub(crate) async fn verdicts(
    thread: &IssueThread,
    task: &TaskId,
    threads: &dyn IssueThreads,
) -> Result<Vec<Outcome>, String> {
    let mut roles: HashMap<RemoteId, Option<String>> = HashMap::new();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let mut outcomes = Vec::new();
    for comment in &thread.comments {
        let Some(header) = MessageHeader::parse(&comment.body) else {
            continue;
        };
        let (Some(gate), Some(result)) = (header.gate.as_deref(), header.result.as_deref()) else {
            continue;
        };
        let passed = match result {
            "approved" => true,
            "rejected" => false,
            _ => continue,
        };
        let Some(&(gate, judge)) = GATES.iter().find(|(name, _)| *name == gate) else {
            continue;
        };
        if header.kind != "verdict"
            || comment.author.kind != AuthorKind::Agent
            || !names(&header.task, &thread.issue.key)
        {
            continue;
        }
        let author = &comment.author.id;
        if !roles.contains_key(author) {
            let role = threads
                .agent_role(author)
                .await
                .map_err(|e| format!("the role of a verdict's author cannot be read: {e}"))?;
            roles.insert(author.clone(), role);
        }
        if roles[author].as_deref() != Some(judge) {
            continue;
        }
        let n = counts.entry(gate).or_default();
        *n += 1;
        let id = OutcomeId::new(format!("{}:{gate}:{n}", thread.issue.key))
            .map_err(|e| e.to_string())?;
        outcomes.push(Outcome {
            id,
            task: task.clone(),
            kind: OutcomeKind::Gate,
            passed,
            summary: format!("{gate} {result} by {judge}"),
            at: Timestamp::from_unix(comment.at.0.div_euclid(1000)),
        });
    }
    Ok(outcomes)
}
