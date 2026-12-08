//! "What each station checked": the newest verdict of every gate, read from the issue's comments
//! (FOGO-94 Decision 3). A verdict counts only when an agent of the factory with the gate's role
//! wrote it, by the author id the orchestrator recorded, never by what the header says.

use crate::evals::domain::MessageHeader;
use crate::factory::domain::{RemoteId, Role, Timestamp};
use crate::workflow::domain::{AuthorKind, IssueThread};

/// A gate of the workflow: a step that can send the issue back, and the role that handles it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gate {
    /// The status key of the step, for example `design_review`.
    pub status_key: String,
    /// The role that handles it.
    pub role: Role,
}

/// An agent of the factory, as Fogón's own state knows it (never Multica's instructions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    /// The agent's ID in the orchestrator.
    pub remote_id: RemoteId,
    /// The agent's name in the factory.
    pub name: String,
    /// Its role in the factory.
    pub role: Role,
}

/// What a gate decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// `result: approved`.
    Approved,
    /// `result: rejected`.
    Rejected,
    /// Any other result, or a thread that may be missing a newer verdict.
    Unknown,
}

impl Verdict {
    /// The value the contract uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Unknown => "unknown",
        }
    }
}

/// The newest counted verdict of one gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The gate's status key.
    pub gate: String,
    /// What it decided.
    pub verdict: Verdict,
    /// How many counted verdicts the gate has given.
    pub pass: u32,
    /// The commit the newest verdict names, when it is 7 to 40 lowercase hex characters.
    pub head: Option<String>,
    /// The factory name of the agent that wrote the newest verdict.
    pub station: String,
    /// When it was written.
    pub at: Timestamp,
}

/// The checks of an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checks {
    /// One entry per gate that has a counted verdict, in workflow order.
    pub entries: Vec<Check>,
    /// The orchestrator cut the thread: every verdict is `unknown`, since a newer one may be missing.
    pub truncated: bool,
}

/// Selects the checks of the issue `key` from its thread.
#[must_use]
pub fn select_checks(
    gates: &[Gate],
    stations: &[Station],
    key: &str,
    thread: &IssueThread,
) -> Checks {
    let mut entries = Vec::new();
    for gate in gates {
        let mut pass = 0_u32;
        let mut newest: Option<(Verdict, Option<String>, &Station, Timestamp)> = None;
        for comment in &thread.comments {
            if comment.author.kind != AuthorKind::Agent {
                continue;
            }
            let Some(station) = stations
                .iter()
                .find(|s| s.remote_id == comment.author.id && s.role == gate.role)
            else {
                continue;
            };
            let Some(header) = MessageHeader::parse(&comment.body) else {
                continue;
            };
            let counts = header.kind == "verdict"
                && header.task == key
                && header.gate.as_deref() == Some(gate.status_key.as_str());
            if !counts {
                continue;
            }
            pass = pass.saturating_add(1);
            let verdict = match header.result.as_deref() {
                Some("approved") => Verdict::Approved,
                Some("rejected") => Verdict::Rejected,
                _ => Verdict::Unknown,
            };
            newest = Some((verdict, header.head, station, comment.at));
        }
        if let Some((verdict, head, station, at)) = newest {
            entries.push(Check {
                gate: gate.status_key.clone(),
                verdict: if thread.truncated {
                    Verdict::Unknown
                } else {
                    verdict
                },
                pass,
                head,
                station: station.name.clone(),
                at,
            });
        }
    }
    Checks {
        entries,
        truncated: thread.truncated,
    }
}
