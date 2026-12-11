//! `adopt` and `forget`: take an entity of the hand-made brigade under sync's control, or release
//! it. Both write the local state only; neither calls a write endpoint of the orchestrator.

use super::apply::{ensure_runtime, sync_change as change};
use super::plan::{SyncContext, SyncError, describe_runtime, safe};
use super::planner::Planner;
use super::sync_port::{Clock, LiveProject, LiveWorkflow, LiveWorkspace};
use crate::factory::domain::{
    ChangeAction, EntityKind, FogonId, NewAgent, NewProject, NewSyncRun, NewWorkflow, RemoteId,
    RuntimeState, SyncChange, SyncOutcome, WorkflowState,
};
use crate::shared::domain::{Name, check_repo_url, normalize_repo_url, quote};

/// What `fogon adopt` takes over, with its arguments already validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdoptTarget {
    /// An agent of `factory.yaml` and the live agent that is it.
    Agent {
        /// Name in `factory.yaml`.
        name: Name,
        /// ID in the orchestrator.
        id: RemoteId,
    },
    /// A project and the live project that is it.
    Project {
        /// Name in `factory.yaml`.
        name: Name,
        /// ID in the orchestrator.
        id: RemoteId,
    },
    /// The workflow of a tracked project.
    Workflow {
        /// Name of the project in `factory.yaml`.
        project: Name,
        /// ID in the orchestrator.
        id: RemoteId,
    },
    /// The daemon a runtime of `factory.yaml` is bound to.
    Runtime {
        /// Name in `factory.yaml`.
        name: Name,
        /// The daemon ID.
        daemon_id: String,
    },
}

/// What `fogon forget` releases, with its arguments already validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForgetTarget {
    /// An agent.
    Agent(Name),
    /// A project, and with it its workflow.
    Project(Name),
    /// The workflow of a project.
    Workflow(Name),
    /// A registry URL sync added.
    Repo(String),
}

fn canonical_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn bad(message: &str) -> SyncError {
    SyncError::Adopt(message.to_owned())
}

fn parse_name(text: &str) -> Result<Name, SyncError> {
    text.parse::<Name>()
        .map_err(|error| SyncError::Adopt(format!("invalid name: {error}")))
}

impl AdoptTarget {
    /// Validates the arguments of `fogon adopt <kind> <name> <id>` without reading anything.
    ///
    /// # Errors
    /// [`SyncError::Adopt`] when the kind is unknown, the name is not a valid name or the ID is
    /// not a canonical UUID.
    pub fn parse(kind: &str, name: &str, id: &str) -> Result<Self, SyncError> {
        if !canonical_uuid(id) {
            return Err(bad(
                "the ID must be a UUID (36 characters, hex digits and '-')",
            ));
        }
        let name = parse_name(name)?;
        let remote = || RemoteId::new(id).map_err(SyncError::from);
        match kind {
            "agent" => Ok(Self::Agent {
                name,
                id: remote()?,
            }),
            "project" => Ok(Self::Project {
                name,
                id: remote()?,
            }),
            "workflow" => Ok(Self::Workflow {
                project: name,
                id: remote()?,
            }),
            "runtime" => Ok(Self::Runtime {
                name,
                daemon_id: id.to_owned(),
            }),
            _ => Err(bad("the kind must be agent, project, workflow or runtime")),
        }
    }
}

impl ForgetTarget {
    /// Validates the arguments of `fogon forget <kind> <name-or-url>` without reading anything.
    ///
    /// # Errors
    /// [`SyncError::Adopt`] when the kind is unknown or the name or URL is not valid.
    pub fn parse(kind: &str, subject: &str) -> Result<Self, SyncError> {
        match kind {
            "agent" => parse_name(subject).map(Self::Agent),
            "project" => parse_name(subject).map(Self::Project),
            "workflow" => parse_name(subject).map(Self::Workflow),
            "repo" => check_repo_url(subject)
                .map(|()| Self::Repo(subject.to_owned()))
                .map_err(|problem| SyncError::Adopt(format!("invalid repo URL: {problem}"))),
            _ => Err(bad("the kind must be agent, project, workflow or repo")),
        }
    }
}

/// Records what an adopt or a forget did.
async fn record(
    ctx: &SyncContext<'_>,
    clock: &dyn Clock,
    changes: Vec<SyncChange>,
) -> Result<(), SyncError> {
    let at = clock.now();
    let run = NewSyncRun {
        scope: ctx.scope.clone(),
        started_at: at,
        finished_at: at,
        outcome: SyncOutcome::Succeeded,
        changes,
    };
    ctx.state.record_sync_run(run).await?;
    Ok(())
}

/// Takes an entity under sync's control. Reads the orchestrator, writes only the state.
///
/// Returns the text to print.
///
/// # Errors
/// [`SyncError::Adopt`] when the entity cannot be adopted; nothing was written.
pub async fn adopt(
    ctx: &SyncContext<'_>,
    target: &AdoptTarget,
    clock: &dyn Clock,
) -> Result<String, SyncError> {
    let mut planner = Planner::load(ctx).await?;
    let (changes, text) = match target {
        AdoptTarget::Agent { name, id } => adopt_agent(ctx, &mut planner, name, id).await?,
        AdoptTarget::Project { name, id } => adopt_project(ctx, &planner, name, id).await?,
        AdoptTarget::Workflow { project, id } => adopt_workflow(ctx, &planner, project, id).await?,
        AdoptTarget::Runtime { name, daemon_id } => {
            adopt_runtime(ctx, &planner, name, daemon_id).await?
        }
    };
    record(ctx, clock, changes).await?;
    Ok(text)
}

async fn adopt_agent(
    ctx: &SyncContext<'_>,
    planner: &mut Planner<'_>,
    name: &Name,
    id: &RemoteId,
) -> Result<(Vec<SyncChange>, String), SyncError> {
    // The agent of a project is named after the project (D105).
    let Some(project) = ctx.factory.projects().iter().find(|p| &p.name == name) else {
        return Err(SyncError::Adopt(format!(
            "agent {name} is not the agent of a project of factory.yaml (a project's agent has its name)"
        )));
    };
    let Some(profile) = ctx.factory.profile_of(project) else {
        return Err(SyncError::Adopt(format!(
            "project {name} has no agent_profile in factory.yaml"
        )));
    };
    let tracked = ctx.state.agents(ctx.scope).await?;
    if tracked.iter().any(|row| &row.name == name) {
        return Err(SyncError::Adopt(format!("agent {name} is already tracked")));
    }
    if let Some(row) = tracked.iter().find(|row| &row.remote_id == id) {
        return Err(SyncError::Adopt(format!(
            "that agent is already tracked as {}",
            row.name
        )));
    }
    let Some(live) = planner.live().agents.iter().find(|a| &a.id == id).cloned() else {
        return Err(bad("the workspace has no live agent with that ID"));
    };
    let runtime = planner.runtime_for(&profile.runtime, profile.provider)?;
    let row = ensure_runtime(ctx, &profile.runtime, &runtime.daemon_id).await?;
    let new = NewAgent {
        name: name.clone(),
        role: None,
        project: Some(name.clone()),
        provider: profile.provider,
        runtime: row.id,
        remote_id: id.clone(),
    };
    let stored = ctx.state.insert_agent(ctx.scope, new).await?;
    let text = format!("adopted agent {name} as {}", quote(&live.name));
    let changes = vec![change(
        ChangeAction::Adopted,
        EntityKind::Agent,
        name.as_str(),
        Some(stored.id),
        Some(id.clone()),
    )];
    Ok((changes, text))
}

async fn adopt_project(
    ctx: &SyncContext<'_>,
    planner: &Planner<'_>,
    name: &Name,
    id: &RemoteId,
) -> Result<(Vec<SyncChange>, String), SyncError> {
    let Some(project) = ctx.factory.projects().iter().find(|p| &p.name == name) else {
        return Err(SyncError::Adopt(format!(
            "project {name} is not in factory.yaml"
        )));
    };
    let projects = ctx.state.projects(ctx.scope).await?;
    if projects
        .iter()
        .any(|row| &row.name == name || &row.remote_id == id)
    {
        return Err(SyncError::Adopt(format!(
            "project {name} or that ID is already tracked"
        )));
    }
    let live = planner.live();
    let Some(live_project) = live.projects.iter().find(|p| &p.id == id) else {
        return Err(bad("the workspace has no live project with that ID"));
    };
    let mut team = Vec::new();
    let mut missing = Vec::new();
    for member in &project.team {
        match ctx.state.agent(ctx.scope, member).await? {
            Some(row) => team.push(row.id),
            None => missing.push(member.to_string()),
        }
    }
    if !missing.is_empty() {
        return Err(SyncError::Adopt(format!(
            "adopt the agents of project {name} first: {}",
            missing.join(", ")
        )));
    }
    let home_repo = project
        .repos
        .iter()
        .find(|repo| repo.home)
        .map_or_else(String::new, |repo| repo.url.clone());
    let new = NewProject {
        name: name.clone(),
        home_repo,
        team,
        remote_id: id.clone(),
    };
    let stored = ctx.state.insert_project(ctx.scope, new).await?;
    let mut changes = vec![change(
        ChangeAction::Adopted,
        EntityKind::Project,
        name.as_str(),
        Some(stored.id.clone()),
        Some(id.clone()),
    )];
    if project.agent_profile.is_some() {
        // A project with an agent has no workflow of its own: it uses Multica's default (D105).
        return Ok((changes, format!("adopted project {name}")));
    }
    let tracked = ctx.state.workflows(ctx.scope).await?;
    let text = match workflow_of(live, live_project, &tracked) {
        Ok(w) => {
            let new = NewWorkflow {
                project: stored.id,
                remote_id: w.id.clone(),
            };
            let row = ctx.state.insert_workflow(ctx.scope, new).await?;
            changes.push(change(
                ChangeAction::Adopted,
                EntityKind::Workflow,
                name.as_str(),
                Some(row.id),
                Some(w.id.clone()),
            ));
            format!("adopted project {name} and its workflow {}", quote(&w.name))
        }
        Err(why) => format!("adopted project {name}; no workflow was adopted: {why}"),
    };
    Ok((changes, text))
}

/// The workflow that is adopted with a project: the one bound to it and to no other project,
/// unless it is the workspace default or already tracked.
fn workflow_of<'a>(
    live: &'a LiveWorkspace,
    project: &LiveProject,
    tracked: &[WorkflowState],
) -> Result<&'a LiveWorkflow, &'static str> {
    let workflow = project
        .workflow_id
        .as_ref()
        .and_then(|id| live.workflows.iter().find(|w| &w.id == id))
        .ok_or("the project is bound to no workflow")?;
    if workflow.is_default {
        Err("its workflow is the workspace default")
    } else if workflow.project_ids.iter().any(|id| id != &project.id) {
        Err("its workflow is bound to other projects too")
    } else if tracked.iter().any(|row| row.remote_id == workflow.id) {
        Err("its workflow is already tracked")
    } else {
        Ok(workflow)
    }
}

async fn adopt_workflow(
    ctx: &SyncContext<'_>,
    planner: &Planner<'_>,
    project: &Name,
    id: &RemoteId,
) -> Result<(Vec<SyncChange>, String), SyncError> {
    let Some(row) = ctx.state.project(ctx.scope, project).await? else {
        return Err(SyncError::Adopt(format!(
            "project {project} is not tracked; adopt it first"
        )));
    };
    if ctx.state.workflow(ctx.scope, &row.id).await?.is_some() {
        return Err(SyncError::Adopt(format!(
            "project {project} already has a tracked workflow"
        )));
    }
    let Some(live) = planner.live().workflows.iter().find(|w| &w.id == id) else {
        return Err(bad("the workspace has no workflow with that ID"));
    };
    if live.is_default {
        return Err(bad("that workflow is the workspace default"));
    }
    let tracked = ctx.state.workflows(ctx.scope).await?;
    if tracked.iter().any(|w| &w.remote_id == id) {
        return Err(bad("that workflow is already tracked"));
    }
    let new = NewWorkflow {
        project: row.id,
        remote_id: id.clone(),
    };
    let stored = ctx.state.insert_workflow(ctx.scope, new).await?;
    let text = format!(
        "adopted workflow {} for project {project}",
        quote(&live.name)
    );
    let changes = vec![change(
        ChangeAction::Adopted,
        EntityKind::Workflow,
        project.as_str(),
        Some(stored.id),
        Some(id.clone()),
    )];
    Ok((changes, text))
}

async fn adopt_runtime(
    ctx: &SyncContext<'_>,
    planner: &Planner<'_>,
    name: &Name,
    daemon_id: &str,
) -> Result<(Vec<SyncChange>, String), SyncError> {
    let Some(runtime) = ctx.factory.runtimes().iter().find(|r| &r.name == name) else {
        return Err(SyncError::Adopt(format!(
            "runtime {name} is not in factory.yaml"
        )));
    };
    let Some(machine) = &runtime.machine else {
        return Err(SyncError::Adopt(format!(
            "runtime {name} has no 'machine' in factory.yaml"
        )));
    };
    let suffix = format!(" ({machine})");
    let live = planner.live();
    let Some(found) = live
        .runtimes
        .iter()
        .find(|r| r.local && r.daemon_id == daemon_id && r.name.ends_with(&suffix))
    else {
        return Err(SyncError::Adopt(format!(
            "no local runtime of machine {machine} in Multica belongs to daemon {}",
            safe(daemon_id)
        )));
    };
    let new_side = describe_runtime(found);
    let remote = RemoteId::new(daemon_id)?;
    let (row, text): (RuntimeState, String) =
        if let Some(old) = ctx.state.runtime(ctx.scope, name).await? {
            let old_side = live
                .runtimes
                .iter()
                .find(|r| r.daemon_id == old.remote_id.as_str())
                .map_or_else(
                    || format!("daemon {}", safe(old.remote_id.as_str())),
                    describe_runtime,
                );
            let row = RuntimeState {
                remote_id: remote.clone(),
                ..old
            };
            ctx.state.update_runtime(ctx.scope, row.clone()).await?;
            (row, format!("runtime {name}: {old_side} → {new_side}"))
        } else {
            let row = ensure_runtime(ctx, name, daemon_id).await?;
            (row, format!("runtime {name} is now bound to {new_side}"))
        };
    let changes = vec![change(
        ChangeAction::Adopted,
        EntityKind::Runtime,
        name.as_str(),
        Some(row.id),
        Some(remote),
    )];
    Ok((changes, text))
}

/// Releases an entity from sync's control: removes its state row and touches nothing in the
/// orchestrator.
///
/// Returns the text to print.
///
/// # Errors
/// [`SyncError::Adopt`] when the entity is not tracked; [`SyncError::State`] with `InUse` when
/// an agent is still in a tracked team.
pub async fn forget(
    ctx: &SyncContext<'_>,
    target: &ForgetTarget,
    clock: &dyn Clock,
) -> Result<String, SyncError> {
    let (changes, text) = match target {
        ForgetTarget::Agent(name) => forget_agent(ctx, name).await?,
        ForgetTarget::Project(name) => forget_project(ctx, name).await?,
        ForgetTarget::Workflow(name) => forget_workflow(ctx, name).await?,
        ForgetTarget::Repo(url) => forget_repo(ctx, url).await?,
    };
    record(ctx, clock, changes).await?;
    Ok(text)
}

fn untracked(what: &str, name: &dyn std::fmt::Display) -> SyncError {
    SyncError::Adopt(format!("{what} {name} is not tracked"))
}

fn forgotten(kind: EntityKind, subject: &str, row: (FogonId, Option<RemoteId>)) -> SyncChange {
    change(ChangeAction::Forgotten, kind, subject, Some(row.0), row.1)
}

type Forgotten = Result<(Vec<SyncChange>, String), SyncError>;

async fn forget_agent(ctx: &SyncContext<'_>, name: &Name) -> Forgotten {
    let row = ctx
        .state
        .agent(ctx.scope, name)
        .await?
        .ok_or_else(|| untracked("agent", name))?;
    ctx.state.remove_agent(ctx.scope, &row.id).await?;
    let done = forgotten(
        EntityKind::Agent,
        name.as_str(),
        (row.id, Some(row.remote_id)),
    );
    Ok((vec![done], format!("forgot agent {name}")))
}

async fn forget_project(ctx: &SyncContext<'_>, name: &Name) -> Forgotten {
    let row = ctx
        .state
        .project(ctx.scope, name)
        .await?
        .ok_or_else(|| untracked("project", name))?;
    let workflow = ctx.state.workflow(ctx.scope, &row.id).await?;
    ctx.state.remove_project(ctx.scope, &row.id).await?;
    let mut done = vec![forgotten(
        EntityKind::Project,
        name.as_str(),
        (row.id, Some(row.remote_id)),
    )];
    if let Some(workflow) = workflow {
        done.push(forgotten(
            EntityKind::Workflow,
            name.as_str(),
            (workflow.id, Some(workflow.remote_id)),
        ));
    }
    Ok((done, format!("forgot project {name} and its workflow")))
}

async fn forget_workflow(ctx: &SyncContext<'_>, name: &Name) -> Forgotten {
    let project = ctx
        .state
        .project(ctx.scope, name)
        .await?
        .ok_or_else(|| untracked("project", name))?;
    let row = ctx
        .state
        .workflow(ctx.scope, &project.id)
        .await?
        .ok_or_else(|| untracked("workflow of project", name))?;
    ctx.state.remove_workflow(ctx.scope, &row.id).await?;
    let done = forgotten(
        EntityKind::Workflow,
        name.as_str(),
        (row.id, Some(row.remote_id)),
    );
    Ok((vec![done], format!("forgot the workflow of project {name}")))
}

async fn forget_repo(ctx: &SyncContext<'_>, url: &str) -> Forgotten {
    let wanted = normalize_repo_url(url);
    let row = ctx
        .state
        .registry_repos(ctx.scope)
        .await?
        .into_iter()
        .find(|row| normalize_repo_url(&row.url) == wanted)
        .ok_or_else(|| untracked("registry repo", &safe(url)))?;
    ctx.state.remove_registry_repo(ctx.scope, &row.id).await?;
    let done = forgotten(EntityKind::Repo, &row.url, (row.id, None));
    Ok((vec![done], format!("forgot registry repo {}", safe(url))))
}
