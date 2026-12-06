//! Proposals as files: `proposals/<uuid v7>.json` in the memory repo, one commit each (ADR 0009).

use std::fs;
use std::path::Path;

use fogon_core::memory::application::MemoryError;
use fogon_core::memory::domain::{
    Change, MAX_PENDING, MemoryRef, Proposal, ProposalId, ProposalSummary, RoleId, parse_memory,
    slug,
};
use serde::{Deserialize, Serialize};

use crate::git::{FileChange, Plan, one_line, subject};

/// The file format; keys are written in this order.
#[derive(Serialize, Deserialize)]
struct Stored {
    id: String,
    role: String,
    kind: String,
    title: Option<String>,
    body: Option<String>,
    target: Option<String>,
    reason: String,
    agent: String,
    task: String,
    created_at: String,
}

/// Path of a proposal file, relative to the repo root.
pub(crate) fn file_path(id: &ProposalId) -> String {
    format!("proposals/{id}.json")
}

/// The pretty-printed JSON of a proposal.
pub(crate) fn render(proposal: &Proposal) -> Result<String, MemoryError> {
    let stored = Stored {
        id: proposal.id.to_string(),
        role: proposal.role.to_string(),
        kind: proposal.change.kind().as_str().to_owned(),
        title: proposal.change.title().map(str::to_owned),
        body: proposal.change.body().map(str::to_owned),
        target: proposal.change.target().map(ToString::to_string),
        reason: proposal.reason.clone(),
        agent: proposal.agent.clone(),
        task: proposal.task.to_string(),
        created_at: proposal.created_at.clone(),
    };
    let mut text = serde_json::to_string_pretty(&stored)
        .map_err(|e| MemoryError::Backend(format!("proposal could not be written: {e}")))?;
    text.push('\n');
    Ok(text)
}

/// Read one proposal file; `None` when it is not a well-formed, valid proposal whose `id` is its
/// file name and whose role has a `MEMORY.md`.
fn read_one(root: &Path, stem: &str) -> Option<Proposal> {
    let id: ProposalId = stem.parse().ok()?;
    let text = fs::read_to_string(root.join(file_path(&id))).ok()?;
    let stored: Stored = serde_json::from_str(&text).ok()?;
    if stored.id != stem {
        return None;
    }
    let role: RoleId = stored.role.parse().ok()?;
    let change = match (
        stored.kind.as_str(),
        stored.title,
        stored.body,
        stored.target,
    ) {
        ("add", Some(title), Some(body), None) => Change::Add { title, body },
        ("replace", Some(title), Some(body), Some(t)) => Change::Replace {
            target: role_ref(&role, &t)?,
            title,
            body,
        },
        ("remove", None, None, Some(t)) => Change::Remove {
            target: role_ref(&role, &t)?,
        },
        _ => return None,
    };
    let proposal = Proposal {
        id,
        role,
        change,
        reason: stored.reason,
        agent: stored.agent,
        task: stored.task.parse().ok()?,
        created_at: stored.created_at,
    };
    proposal.validate().ok()?;
    Some(proposal)
}

fn role_ref(role: &RoleId, text: &str) -> Option<MemoryRef> {
    let key = text
        .strip_prefix("role:")?
        .strip_prefix(role.as_str())?
        .strip_prefix('#')?;
    (slug(key) == key && !key.is_empty()).then(|| MemoryRef::Role {
        role: role.clone(),
        slug: key.to_owned(),
    })
}

/// Every pending proposal of the repo (of `role` when given), oldest first. Only files named
/// `<uuid v7>.json` are read; anything malformed is left out.
pub(crate) fn list(root: &Path, role: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError> {
    let dir = root.join("proposals");
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(MemoryError::Backend(format!(
                "proposals/ is unreadable: {}",
                e.kind()
            )));
        }
    };
    let mut found: Vec<Proposal> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            read_one(root, name.strip_suffix(".json")?)
        })
        .filter(|p| role.is_none_or(|r| p.role == *r))
        .collect();
    found.sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
    Ok(found)
}

/// The commit of a new proposal, after the rules that need the repo's current state: the role has
/// a `MEMORY.md`, the target and title fit its entries, the proposal is not a duplicate and the
/// role is under its pending limit.
pub(crate) fn plan_propose(
    root: &Path,
    proposal: &Proposal,
    pending_limit: usize,
) -> Result<(Plan, ProposalSummary), MemoryError> {
    let role = &proposal.role;
    let memory = fs::read_to_string(root.join("roles").join(role.as_str()).join("MEMORY.md"))
        .map_err(|_| MemoryError::Invalid(format!("role {role} has no roles/{role}/MEMORY.md")))?;
    proposal
        .check_against(&parse_memory(&memory).entries)
        .map_err(|e| MemoryError::Invalid(e.to_string()))?;

    let pending = list(root, Some(role))?;
    let key = |p: &Proposal| {
        (
            p.change.kind(),
            p.change.target().map(ToString::to_string),
            p.change.title().map(slug),
        )
    };
    if let Some(same) = pending.iter().find(|p| key(p) == key(proposal)) {
        return Err(MemoryError::Invalid(format!(
            "the same proposal is already pending: {}",
            same.id
        )));
    }
    if pending.len() >= pending_limit {
        return Err(MemoryError::Invalid(format!(
            "{pending_limit} proposals are waiting for the human; try again after they are decided"
        )));
    }

    let message = format!(
        "memory({role}): propose {} \"{}\"\n\nProposal: {}\nProposed-by: {} ({role})\nTask: {}\n",
        proposal.change.kind().as_str(),
        subject(&proposal.label()),
        proposal.id,
        one_line(&proposal.agent),
        proposal.task,
    );
    let plan = Plan {
        changes: vec![FileChange {
            path: file_path(&proposal.id),
            content: Some(render(proposal)?),
        }],
        message,
    };
    Ok((plan, proposal.summary()))
}

/// The pending limit the contract fixes.
pub(crate) const PENDING_LIMIT: usize = MAX_PENDING;
