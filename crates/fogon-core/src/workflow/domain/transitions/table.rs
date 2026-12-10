//! The workflow table of one project, as the guard's policy carries it (ADR 0019).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Most projects a policy may carry.
pub const MAX_PROJECTS: usize = 50;
/// Most steps a project's table may have.
pub const MAX_STEPS: usize = 30;
/// The steps that decide with a verdict.
const GATES: [&str; 4] = [
    "design_review",
    "integration",
    "security_review",
    "qa_review",
];
/// The role that creates the infrastructure and test-suite sub-issues.
pub const CHIEF_OF_STAFF: &str = "chief-of-staff";

/// One step of a project's table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The status key.
    pub status: String,
    /// The role that handles the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handler: Option<String>,
    /// Where an approved or finished step goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Where a rejected step goes back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    /// The send-back by `fogon_kind`, when it is not `back`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub back_by_kind: BTreeMap<String, String>,
}

/// The steps of one project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSteps {
    /// Its steps, in workflow order.
    pub steps: Vec<Step>,
}

/// The `workflow` block of a role's policy. Without it the rule is off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowPolicy {
    /// D19's limit.
    pub limit: u32,
    /// The agent id of every role.
    pub agents: BTreeMap<String, String>,
    /// The table of every project, by project id.
    pub projects: BTreeMap<String, ProjectSteps>,
}

fn is_word(text: &str, allowed: fn(u8) -> bool) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(allowed)
}

fn status_char(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
}

fn id_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

impl WorkflowPolicy {
    /// Whether the block is within its limits.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let status_ok = |s: &String| is_word(s, status_char);
        let optional_ok = |s: &Option<String>| s.as_ref().is_none_or(status_ok);
        (1..=100).contains(&self.limit)
            && self.projects.len() <= MAX_PROJECTS
            && self
                .agents
                .iter()
                .all(|(role, id)| is_word(role, id_char) && is_word(id, id_char))
            && self.projects.iter().all(|(id, project)| {
                is_word(id, id_char)
                    && project.steps.len() <= MAX_STEPS
                    && project.steps.iter().all(|step| {
                        status_ok(&step.status)
                            && optional_ok(&step.next)
                            && optional_ok(&step.back)
                            && step.handler.as_ref().is_none_or(|h| is_word(h, id_char))
                            && step
                                .back_by_kind
                                .iter()
                                .all(|(kind, to)| is_word(kind, status_char) && status_ok(to))
                    })
            })
    }

    /// The table of one project.
    #[must_use]
    pub fn table(&self, project: &str) -> Option<Table> {
        Some(Table {
            limit: self.limit,
            steps: self.projects.get(project)?.steps.clone(),
            agents: self.agents.clone(),
        })
    }
}

/// One project's table with the agents' ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    limit: u32,
    steps: Vec<Step>,
    agents: BTreeMap<String, String>,
}

impl Table {
    fn step(&self, status: &str) -> Option<&Step> {
        self.steps.iter().find(|step| step.status == status)
    }

    /// Whether `status` is a status of the table.
    #[must_use]
    pub fn has(&self, status: &str) -> bool {
        self.step(status).is_some()
    }

    /// The role of step `status`.
    #[must_use]
    pub fn handler(&self, status: &str) -> Option<&str> {
        self.step(status)?.handler.as_deref()
    }

    /// Where step `status` goes forward.
    #[must_use]
    pub fn next(&self, status: &str) -> Option<&str> {
        self.step(status)?.next.as_deref()
    }

    /// Whether `status` is a verdict gate with a send-back.
    #[must_use]
    pub fn is_gate(&self, status: &str) -> bool {
        GATES.contains(&status) && self.step(status).is_some_and(|s| s.back.is_some())
    }

    /// The gate step that leads to `target`: the one whose approval the move to `target` needs.
    #[must_use]
    pub fn gate_before(&self, target: &str) -> Option<&str> {
        self.steps
            .iter()
            .find(|s| s.next.as_deref() == Some(target) && self.is_gate(&s.status))
            .map(|s| s.status.as_str())
    }

    /// Where step `status` goes back to for the issue's `kind`.
    #[must_use]
    pub fn back(&self, status: &str, kind: Option<&str>) -> Option<&str> {
        let step = self.step(status)?;
        kind.and_then(|k| step.back_by_kind.get(k))
            .or(step.back.as_ref())
            .map(String::as_str)
    }

    /// D19's limit.
    #[must_use]
    pub fn limit(&self) -> u32 {
        self.limit
    }

    /// The role of the agent with that id, when it is a brigade role.
    #[must_use]
    pub fn role_of(&self, agent: &str) -> Option<&str> {
        self.agents
            .iter()
            .find(|(_, id)| id.as_str() == agent)
            .map(|(role, _)| role.as_str())
    }

    /// The agent id of `role`.
    #[must_use]
    pub fn agent(&self, role: &str) -> Option<&str> {
        self.agents.get(role).map(String::as_str)
    }
}
