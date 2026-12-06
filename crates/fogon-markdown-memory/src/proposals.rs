//! Proposals as files: `proposals/<uuid v7>.json` in the memory repo, one commit each (ADR 0009).

use std::fs;
use std::path::Path;

use fogon_core::memory::application::{Inbox, MemoryError, Unreadable};
use fogon_core::memory::domain::{
    Change, ChangeKind, EntrySource, MAX_PENDING, MemoryRef, Proposal, ProposalId, ProposalSummary,
    Reason, RoleId, apply_change, parse_memory, slug,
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

/// Read one proposal file into a proposal, without checking its rules (approval does that);
/// `Err` says why the file is unusable, never quoting its content: it must be a regular file with
/// a proposal's shape, whose `id` is its file name and whose role is a `RoleId` with a
/// `MEMORY.md` (CISO N2).
pub(crate) fn read_raw(root: &Path, id: &ProposalId) -> Result<Proposal, String> {
    let path = root.join(file_path(id));
    let meta = fs::symlink_metadata(&path).map_err(|e| format!("unreadable: {}", e.kind()))?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("unreadable: {}", e.kind()))?;
    let stored: Stored = serde_json::from_str(&text)
        .map_err(|e| format!("not a proposal file ({:?} error in the JSON)", e.classify()))?;
    if stored.id != id.as_str() {
        return Err("its id differs from its file name".into());
    }
    let role: RoleId = stored
        .role
        .parse()
        .map_err(|_| "its role is not a valid role id".to_owned())?;
    if !root.join(role_file(&role)).is_file() {
        return Err(format!("role {role} has no roles/{role}/MEMORY.md"));
    }
    let bad_target = || "its target is not an entry ref of its role".to_owned();
    let change = match (
        stored.kind.as_str(),
        stored.title,
        stored.body,
        stored.target,
    ) {
        ("add", Some(title), Some(body), None) => Change::Add { title, body },
        ("replace", Some(title), Some(body), Some(t)) => Change::Replace {
            target: role_ref(&role, &t).ok_or_else(bad_target)?,
            title,
            body,
        },
        ("remove", None, None, Some(t)) => Change::Remove {
            target: role_ref(&role, &t).ok_or_else(bad_target)?,
        },
        _ => return Err("its fields do not fit its kind".into()),
    };
    Ok(Proposal {
        id: id.clone(),
        role,
        change,
        reason: stored.reason,
        agent: stored.agent,
        task: stored
            .task
            .parse()
            .map_err(|_| "its task is not <project>/<issue key>".to_owned())?,
        created_at: stored.created_at,
    })
}

/// Path of a role's memory file, relative to the repo root.
pub(crate) fn role_file(role: &RoleId) -> String {
    format!("roles/{role}/MEMORY.md")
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

/// Every pending proposal of the repo (of `role` when given), oldest first, as agents see them:
/// only valid ones.
pub(crate) fn list(root: &Path, role: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError> {
    let mut inbox = inbox(root, role)?;
    inbox.pending.retain(|p| p.validate().is_ok());
    Ok(inbox.pending)
}

/// Every readable proposal (of `role` when given), oldest first, and the files that are not
/// usable. Only files named `<uuid v7>.json` are looked at; any other name is ignored (CISO N2).
pub(crate) fn inbox(root: &Path, role: Option<&RoleId>) -> Result<Inbox, MemoryError> {
    let dir = root.join("proposals");
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Inbox::default()),
        Err(e) => {
            return Err(MemoryError::Backend(format!(
                "proposals/ is unreadable: {}",
                e.kind()
            )));
        }
    };
    let mut inbox = Inbox::default();
    for entry in entries.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(id) = name
            .strip_suffix(".json")
            .and_then(|stem| stem.parse::<ProposalId>().ok())
        else {
            continue;
        };
        match read_raw(root, &id) {
            Ok(p) if role.is_none_or(|r| p.role == *r) => inbox.pending.push(p),
            Ok(_) => {}
            Err(reason) => inbox.unreadable.push(Unreadable { file: name, reason }),
        }
    }
    inbox
        .pending
        .sort_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)));
    inbox.unreadable.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(inbox)
}

/// A proposal and the change it would make, evaluated against the current files.
pub(crate) struct Evaluated {
    pub(crate) proposal: Proposal,
    pub(crate) path: String,
    pub(crate) before: String,
    /// The new file, or why approval refuses.
    pub(crate) after: Result<String, String>,
}

fn no_proposal(id: &ProposalId) -> MemoryError {
    MemoryError::Invalid(format!("no pending proposal {id}"))
}

/// Read proposal `id` and run everything approval checks, without writing.
pub(crate) fn evaluate(
    root: &Path,
    id: &ProposalId,
    today: &str,
) -> Result<Evaluated, MemoryError> {
    if fs::symlink_metadata(root.join(file_path(id))).is_err() {
        return Err(no_proposal(id));
    }
    let proposal = read_raw(root, id)
        .map_err(|reason| MemoryError::Invalid(format!("proposal {id} is unreadable: {reason}")))?;
    let path = role_file(&proposal.role);
    let before = fs::read_to_string(root.join(&path))
        .map_err(|e| MemoryError::Invalid(format!("{path} is unreadable: {}", e.kind())))?;
    let source = EntrySource {
        agent: proposal.agent.clone(),
        task: proposal.task.to_string(),
        date: today.to_owned(),
    };
    let after = proposal
        .check_for_approval(&parse_memory(&before).entries)
        .and_then(|()| apply_change(&before, &proposal.change, &source))
        .map_err(|e| e.to_string());
    Ok(Evaluated {
        proposal,
        path,
        before,
        after,
    })
}

/// What a plan decided, before the commit gives it a short id.
pub(crate) struct Decision {
    pub(crate) role: Option<RoleId>,
    pub(crate) kind: Option<ChangeKind>,
    pub(crate) label: String,
}

/// The commit of an approval: the role's `MEMORY.md` changed and the proposal deleted.
pub(crate) fn plan_approve(
    root: &Path,
    id: &ProposalId,
    today: &str,
) -> Result<(Plan, Decision), MemoryError> {
    let Evaluated {
        proposal,
        path,
        after,
        ..
    } = evaluate(root, id, today)?;
    let content = after.map_err(MemoryError::Invalid)?;
    let (role, kind, label) = (&proposal.role, proposal.change.kind(), proposal.label());
    let message = format!(
        "memory({role}): {} \"{}\"\n\nProposal: {id}\nProposed-by: {} ({role})\nTask: {}\nDecision: approved\n",
        kind.as_str(),
        subject(&label),
        one_line(&proposal.agent),
        proposal.task,
    );
    let plan = Plan {
        changes: vec![
            FileChange {
                path,
                content: Some(content),
            },
            FileChange {
                path: file_path(id),
                content: None,
            },
        ],
        message,
    };
    let decision = Decision {
        role: Some(role.clone()),
        kind: Some(kind),
        label,
    };
    Ok((plan, decision))
}

/// The commit of a rejection: the proposal file deleted, even when it is malformed.
pub(crate) fn plan_reject(
    root: &Path,
    id: &ProposalId,
    reason: &Reason,
) -> Result<(Plan, Decision), MemoryError> {
    match fs::symlink_metadata(root.join(file_path(id))) {
        Ok(meta) if !meta.is_dir() => {}
        _ => return Err(no_proposal(id)),
    }
    let found = read_raw(root, id).ok();
    let (scope, trailers) = match &found {
        Some(p) => (
            p.role.to_string(),
            format!(
                "Proposed-by: {} ({})\nTask: {}\n",
                one_line(&p.agent),
                p.role,
                p.task
            ),
        ),
        None => ("unknown".to_owned(), String::new()),
    };
    let message = format!(
        "memory({scope}): reject proposal {id}\n\nProposal: {id}\n{trailers}Decision: rejected\nReason: {}\n",
        one_line(reason.as_str()),
    );
    let plan = Plan {
        changes: vec![FileChange {
            path: file_path(id),
            content: None,
        }],
        message,
    };
    let decision = Decision {
        role: found.map(|p| p.role),
        kind: None,
        label: id.to_string(),
    };
    Ok((plan, decision))
}

/// The commit of a forget: the entry removed from its role's `MEMORY.md`.
pub(crate) fn plan_forget(
    root: &Path,
    target: &MemoryRef,
    reason: &Reason,
) -> Result<(Plan, Decision), MemoryError> {
    let MemoryRef::Role { role, slug: key } = target else {
        return Err(MemoryError::Invalid(format!("no entry {target}")));
    };
    let path = role_file(role);
    let no_entry = || MemoryError::Invalid(format!("no entry {target}"));
    let text = fs::read_to_string(root.join(&path)).map_err(|_| no_entry())?;
    let title = parse_memory(&text)
        .entries
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, entry)| entry.title)
        .ok_or_else(no_entry)?;
    let unused = EntrySource {
        agent: String::new(),
        task: String::new(),
        date: String::new(),
    };
    let content = apply_change(
        &text,
        &Change::Remove {
            target: target.clone(),
        },
        &unused,
    )
    .map_err(|e| MemoryError::Invalid(e.to_string()))?;
    let message = format!(
        "memory({role}): forget \"{}\"\n\nRef: {target}\nDecision: forgotten\nReason: {}\n",
        subject(&title),
        one_line(reason.as_str()),
    );
    let plan = Plan {
        changes: vec![FileChange {
            path,
            content: Some(content),
        }],
        message,
    };
    let decision = Decision {
        role: Some(role.clone()),
        kind: None,
        label: target.to_string(),
    };
    Ok((plan, decision))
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
    let memory = fs::read_to_string(root.join(role_file(role)))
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
