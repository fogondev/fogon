//! The plan as text a person can review.

use std::fmt::Write as _;

use super::plan::{ChangeData, PlanAction, PlannedChange, SyncPlan, date_of, safe};
use crate::factory::domain::EntityKind;

/// Width of the `symbol verb subject` column.
const COLUMN: usize = 38;

const GROUPS: [(EntityKind, &str); 5] = [
    (EntityKind::Status, "Statuses"),
    (EntityKind::Agent, "Agents"),
    (EntityKind::Workflow, "Workflows"),
    (EntityKind::Project, "Projects"),
    (EntityKind::Repo, "Registry repos"),
];

impl SyncPlan {
    /// The plan as text: the header, one group per kind in a fixed order, the deletes apart at
    /// the end, then blockers, warnings, the counts and the fingerprint. Text that comes from the
    /// orchestrator is quoted, so nothing in it can act on a terminal.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!(
            "Orchestrator: {}, workspace {}\n\n",
            safe(&self.destination),
            safe(&self.workspace)
        );
        let (deletes, others): (Vec<&PlannedChange>, Vec<&PlannedChange>) = self
            .changes
            .iter()
            .partition(|change| change.action == PlanAction::Delete);
        if self.changes.is_empty() && self.blockers.is_empty() {
            out.push_str("No changes. Multica matches factory.yaml.\n");
        }
        for (kind, title) in GROUPS {
            let group: Vec<&&PlannedChange> =
                others.iter().filter(|change| change.kind == kind).collect();
            if group.is_empty() {
                continue;
            }
            let _ = writeln!(out, "{title}");
            for change in group {
                line(&mut out, change);
            }
        }
        if !deletes.is_empty() {
            out.push_str("\nDELETES (need --confirm-deletes)\n");
            for change in &deletes {
                line(&mut out, change);
            }
        }
        if !self.blockers.is_empty() {
            out.push_str("\nBlocked:\n");
            for blocker in &self.blockers {
                let _ = writeln!(out, "  ! {blocker}");
            }
        }
        if !self.warnings.is_empty() {
            out.push_str("\nWarnings\n");
            for warning in &self.warnings {
                let _ = writeln!(out, "  ! {warning}");
            }
        }
        out.push('\n');
        if !self.changes.is_empty() {
            let count = |action| {
                self.changes
                    .iter()
                    .filter(|change| change.action == action)
                    .count()
            };
            let _ = writeln!(
                out,
                "Plan: {} to create, {} to update, {} to delete.",
                count(PlanAction::Create),
                count(PlanAction::Update),
                count(PlanAction::Delete)
            );
        }
        if self.blockers.is_empty() {
            // With no changes there is nothing to apply, so there is no fingerprint to print.
            if !self.changes.is_empty() {
                let _ = writeln!(out, "Plan fingerprint: {}", self.fingerprint);
                let confirm = if deletes.is_empty() {
                    ""
                } else {
                    " --confirm-deletes"
                };
                let _ = writeln!(
                    out,
                    "Apply it with: fogon sync --apply {}{confirm}",
                    self.fingerprint
                );
            }
        } else {
            out.push_str("The plan has blockers: fix them and run 'fogon sync' again.\n");
        }
        out
    }
}

impl PlannedChange {
    /// Why the change is planned, as the text plan prints it.
    #[must_use]
    pub fn reason_text(&self) -> String {
        match &self.data {
            ChangeData::RegistryRemove { added_at, .. } => {
                format!("(added by fogon sync on {})", date_of(*added_at))
            }
            _ => self.reason.clone(),
        }
    }

    /// The reason and, for an update, the fields that differ (`name: old → new`), on one line.
    /// The text may hold what the orchestrator sent: it is untrusted.
    #[must_use]
    pub fn detail(&self) -> String {
        let mut text = self.reason_text();
        for field in &self.fields {
            let _ = write!(text, "; {}: {}", field.name, field.detail);
        }
        text
    }
}

fn line(out: &mut String, change: &PlannedChange) {
    let (symbol, text) = match (&change.data, change.action) {
        (ChangeData::RegistryAdd { url }, _) => ('+', format!("add {}", safe(url))),
        (ChangeData::RegistryRemove { url, .. }, _) => {
            ('-', format!("remove registry repo {}", safe(url)))
        }
        (ChangeData::DetachRepo { project, url, .. }, _) => (
            '-',
            format!("detach repo {} from project {project}", safe(url)),
        ),
        (ChangeData::AgentArchive { name, .. }, _) => ('-', format!("archive agent {name}")),
        (ChangeData::ProjectArchive { name, .. }, _) => ('-', format!("archive project {name}")),
        (_, PlanAction::Create) => ('+', format!("create {}", safe(&change.subject))),
        (_, PlanAction::Update) => ('~', format!("update {}", safe(&change.subject))),
        (_, PlanAction::Delete) => ('-', format!("delete {}", safe(&change.subject))),
    };
    let reason = change.reason_text();
    let _ = writeln!(out, "  {:<COLUMN$}  {reason}", format!("{symbol} {text}"));
    for field in &change.fields {
        let _ = writeln!(out, "      {}: {}", field.name, field.detail);
    }
}
