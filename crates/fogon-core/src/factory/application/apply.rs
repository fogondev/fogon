//! `apply_sync`: recomputes the plan, checks it is the one the human reviewed and applies it one
//! change at a time, writing the state right after each remote call (decision 4 of the spec).

use std::collections::HashMap;
use std::fmt::Write as _;

use super::plan::{
    AgentChange, ChangeData, PlanAction, PlannedChange, ProjectChange, SyncContext, SyncError,
    plan_sync, safe,
};
use super::ports::OrchestratorError;
use super::sync_port::{Clock, OrchestratorSync, ProjectSpec, RegistryWrite};
use crate::factory::domain::{
    AgentState, ChangeAction, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo,
    NewRuntime, NewSyncRun, ProjectState, RemoteId, RuntimeState, SyncChange, SyncOutcome,
};
use crate::shared::domain::Name;

/// What an apply did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    /// How the run ended.
    pub outcome: SyncOutcome,
    /// The changes that were applied, in order.
    pub changes: Vec<SyncChange>,
    /// Why it stopped, when it did not apply everything.
    pub failure: Option<SyncError>,
}

impl ApplyReport {
    /// The applied changes as text, one per line, then a summary. Subjects are quoted when they
    /// hold anything a terminal could act on.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for change in &self.changes {
            let _ = writeln!(
                out,
                "{} {} {}",
                change.action.id(),
                change.kind.id(),
                safe(&change.subject)
            );
        }
        let _ = writeln!(
            out,
            "Applied {} changes ({}).",
            self.changes.len(),
            self.outcome.id()
        );
        out
    }
}

/// Applies the plan the human reviewed.
///
/// The plan is recomputed from the current `factory.yaml`, state and orchestrator. Nothing is
/// written unless it has no blockers, its fingerprint is `expected` and, when it deletes,
/// `confirm_deletes` is set. Once applying starts, the first failure stops it: the report then
/// says what was applied and why it stopped, and the run is recorded as `Partial` or `Failed`.
///
/// # Errors
/// [`SyncError`] when the plan cannot be computed or is refused; nothing was changed.
pub async fn apply_sync(
    ctx: &SyncContext<'_>,
    expected: &str,
    confirm_deletes: bool,
    clock: &dyn Clock,
) -> Result<ApplyReport, SyncError> {
    let plan = plan_sync(ctx).await?;
    if !plan.blockers.is_empty() {
        return Err(SyncError::Blocked(plan.blockers));
    }
    if plan.fingerprint != expected {
        return Err(SyncError::FingerprintMismatch {
            expected: safe(expected),
            current: plan.fingerprint,
        });
    }
    if plan.delete_count() > 0 && !confirm_deletes {
        return Err(SyncError::DeletesNotConfirmed(plan.delete_count()));
    }
    if plan.changes.is_empty() {
        return Ok(ApplyReport {
            outcome: SyncOutcome::Succeeded,
            changes: Vec::new(),
            failure: None,
        });
    }
    let started_at = clock.now();
    let mut applier = Applier::load(ctx, clock).await?;
    let mut failure = applier.run(&plan.changes).await.err();
    let changes = std::mem::take(&mut applier.applied);
    let outcome = match (&failure, changes.is_empty()) {
        (None, _) => SyncOutcome::Succeeded,
        (Some(_), true) => SyncOutcome::Failed,
        (Some(_), false) => SyncOutcome::Partial,
    };
    let run = NewSyncRun {
        scope: ctx.scope.clone(),
        started_at,
        finished_at: clock.now(),
        outcome,
        changes: changes.clone(),
    };
    if let Err(error) = ctx.state.record_sync_run(run).await {
        failure.get_or_insert(error.into());
    }
    Ok(ApplyReport {
        outcome,
        changes,
        failure,
    })
}

/// One change of a run.
pub(super) fn sync_change(
    action: ChangeAction,
    kind: EntityKind,
    subject: &str,
    fogon_id: Option<FogonId>,
    remote_id: Option<RemoteId>,
) -> SyncChange {
    SyncChange {
        action,
        kind,
        subject: subject.to_owned(),
        fogon_id,
        remote_id,
    }
}

fn internal(what: &str) -> SyncError {
    SyncError::Config(format!("the plan is inconsistent: {what}"))
}

/// A 404 on a delete means it is already done.
/// Archives a live agent; without a remote ID it is already archived in Multica (which answers 409 to a
/// second archive), so only its state row is left to remove.
async fn archive_agent(
    orchestrator: &dyn OrchestratorSync,
    remote: Option<&RemoteId>,
) -> Result<(), SyncError> {
    match remote {
        Some(id) => gone(orchestrator.archive_agent(id).await),
        None => Ok(()),
    }
}

fn gone(result: Result<(), OrchestratorError>) -> Result<(), SyncError> {
    match result {
        Ok(()) | Err(OrchestratorError::NotFound) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// The state row of a `factory.yaml` runtime, inserted bound to `daemon_id` when there is none.
pub(super) async fn ensure_runtime(
    ctx: &SyncContext<'_>,
    name: &Name,
    daemon_id: &str,
) -> Result<RuntimeState, SyncError> {
    if let Some(row) = ctx.state.runtime(ctx.scope, name).await? {
        return Ok(row);
    }
    let kind = ctx
        .factory
        .runtimes()
        .iter()
        .find(|runtime| &runtime.name == name)
        .map(|runtime| runtime.kind)
        .ok_or_else(|| internal("a runtime that is not in factory.yaml"))?;
    let new = NewRuntime {
        name: name.clone(),
        kind,
        remote_id: RemoteId::new(daemon_id)?,
    };
    Ok(ctx.state.insert_runtime(ctx.scope, new).await?)
}

struct Applier<'a> {
    ctx: &'a SyncContext<'a>,
    clock: &'a dyn Clock,
    /// Remote IDs of the agents, by Fogón name.
    agent_ids: HashMap<Name, RemoteId>,
    registry_added: bool,
    registry_removed: bool,
    applied: Vec<SyncChange>,
}

impl<'a> Applier<'a> {
    async fn load(ctx: &'a SyncContext<'a>, clock: &'a dyn Clock) -> Result<Self, SyncError> {
        let agent_ids = ctx
            .state
            .agents(ctx.scope)
            .await?
            .into_iter()
            .map(|row| (row.name, row.remote_id))
            .collect();
        Ok(Self {
            ctx,
            clock,
            agent_ids,
            registry_added: false,
            registry_removed: false,
            applied: Vec::new(),
        })
    }

    #[allow(clippy::too_many_lines)] // one arm per kind of change; splitting it hides the shape
    async fn run(&mut self, changes: &[PlannedChange]) -> Result<(), SyncError> {
        let orchestrator = self.ctx.orchestrator;
        for change in changes {
            let remote = change.remote_id.clone();
            match &change.data {
                ChangeData::RegistryAdd { .. } if !self.registry_added => {
                    self.registry_added = true;
                    self.registry_add(changes).await?;
                }
                ChangeData::RegistryRemove { .. } if !self.registry_removed => {
                    self.registry_removed = true;
                    self.registry_remove(changes).await?;
                }
                ChangeData::RegistryAdd { .. } | ChangeData::RegistryRemove { .. } => {}
                ChangeData::Agent(agent) => self.agent(change, agent).await?,
                ChangeData::WorkflowForget { state_id, .. } => {
                    self.ctx
                        .state
                        .remove_workflow(self.ctx.scope, state_id)
                        .await?;
                    self.applied.push(sync_change(
                        ChangeAction::Deleted,
                        EntityKind::Workflow,
                        &change.subject,
                        Some(state_id.clone()),
                        remote,
                    ));
                }
                ChangeData::Project(project) => self.project(change, project).await?,
                ChangeData::DetachRepo {
                    project_remote_id,
                    resource_id,
                    url,
                    ..
                } => {
                    gone(
                        orchestrator
                            .remove_project_resource(project_remote_id, resource_id)
                            .await,
                    )?;
                    self.applied.push(sync_change(
                        ChangeAction::Deleted,
                        EntityKind::Repo,
                        url,
                        None,
                        Some(resource_id.clone()),
                    ));
                }
                ChangeData::ProjectArchive { name, state_id } => {
                    let id = remote.ok_or_else(|| internal("a delete without a remote ID"))?;
                    gone(orchestrator.archive_project(&id).await)?;
                    self.ctx
                        .state
                        .remove_project(self.ctx.scope, state_id)
                        .await?;
                    self.applied.push(sync_change(
                        ChangeAction::Deleted,
                        EntityKind::Project,
                        name.as_str(),
                        Some(state_id.clone()),
                        Some(id),
                    ));
                }
                ChangeData::AgentArchive { name, state_id } => {
                    archive_agent(orchestrator, remote.as_ref()).await?;
                    self.ctx
                        .state
                        .remove_agent(self.ctx.scope, state_id)
                        .await?;
                    self.applied.push(sync_change(
                        ChangeAction::Deleted,
                        EntityKind::Agent,
                        name.as_str(),
                        Some(state_id.clone()),
                        remote.clone(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// One registry write adding every URL of the plan; entries already there go back as received.
    async fn registry_add(&mut self, changes: &[PlannedChange]) -> Result<(), SyncError> {
        let live = self.ctx.orchestrator.snapshot().await?;
        let mut entries: Vec<RegistryWrite> =
            live.registry.into_iter().map(RegistryWrite::Keep).collect();
        let urls: Vec<&String> = changes
            .iter()
            .filter_map(|change| match &change.data {
                ChangeData::RegistryAdd { url } => Some(url),
                _ => None,
            })
            .collect();
        entries.extend(urls.iter().map(|url| RegistryWrite::Add((*url).clone())));
        self.ctx.orchestrator.set_registry(&entries).await?;
        let rows = self.ctx.state.registry_repos(self.ctx.scope).await?;
        for url in urls {
            if let Some(old) = rows.iter().find(|row| &row.url == url) {
                self.ctx
                    .state
                    .remove_registry_repo(self.ctx.scope, &old.id)
                    .await?;
            }
            let row = self
                .ctx
                .state
                .insert_registry_repo(
                    self.ctx.scope,
                    NewRegistryRepo {
                        url: url.clone(),
                        added_at: self.clock.now(),
                    },
                )
                .await?;
            self.applied.push(sync_change(
                ChangeAction::Created,
                EntityKind::Repo,
                url,
                Some(row.id),
                None,
            ));
        }
        Ok(())
    }

    /// One registry write dropping every URL sync added that is no longer wanted.
    async fn registry_remove(&mut self, changes: &[PlannedChange]) -> Result<(), SyncError> {
        let removals: Vec<(&FogonId, &String)> = changes
            .iter()
            .filter_map(|change| match &change.data {
                ChangeData::RegistryRemove { state_id, url, .. } => Some((state_id, url)),
                _ => None,
            })
            .collect();
        let live = self.ctx.orchestrator.snapshot().await?;
        let entries: Vec<RegistryWrite> = live
            .registry
            .into_iter()
            .filter(|entry| !removals.iter().any(|(_, gone)| **gone == entry.url))
            .map(RegistryWrite::Keep)
            .collect();
        self.ctx.orchestrator.set_registry(&entries).await?;
        for (state_id, url) in removals {
            self.ctx
                .state
                .remove_registry_repo(self.ctx.scope, state_id)
                .await?;
            self.applied.push(sync_change(
                ChangeAction::Deleted,
                EntityKind::Repo,
                url,
                Some(state_id.clone()),
                None,
            ));
        }
        Ok(())
    }

    async fn agent(
        &mut self,
        change: &PlannedChange,
        agent: &AgentChange,
    ) -> Result<(), SyncError> {
        let runtime = ensure_runtime(self.ctx, &agent.runtime, &agent.daemon_id).await?;
        let created = change.action == PlanAction::Create;
        let remote = if created {
            self.ctx.orchestrator.create_agent(&agent.spec).await?
        } else {
            let id = change
                .remote_id
                .clone()
                .ok_or_else(|| internal("an update without a remote ID"))?;
            self.ctx.orchestrator.update_agent(&id, &agent.spec).await?;
            id
        };
        let state_id = match &agent.state_id {
            Some(id) if created => {
                let row = AgentState {
                    id: id.clone(),
                    name: agent.name.clone(),
                    role: None,
                    project: Some(agent.project.clone()),
                    provider: agent.provider,
                    runtime: runtime.id,
                    remote_id: remote.clone(),
                };
                self.ctx.state.update_agent(self.ctx.scope, row).await?;
                id.clone()
            }
            Some(id) => id.clone(),
            None => {
                let new = NewAgent {
                    name: agent.name.clone(),
                    role: None,
                    project: Some(agent.project.clone()),
                    provider: agent.provider,
                    runtime: runtime.id,
                    remote_id: remote.clone(),
                };
                self.ctx.state.insert_agent(self.ctx.scope, new).await?.id
            }
        };
        self.agent_ids.insert(agent.name.clone(), remote.clone());
        let action = if created {
            ChangeAction::Created
        } else {
            ChangeAction::Updated
        };
        self.applied.push(sync_change(
            action,
            EntityKind::Agent,
            &change.subject,
            Some(state_id),
            Some(remote),
        ));
        Ok(())
    }

    async fn team_ids(&self, project: &ProjectChange) -> Result<Vec<FogonId>, SyncError> {
        let mut ids = Vec::new();
        for name in &project.team {
            let row = self.ctx.state.agent(self.ctx.scope, name).await?;
            ids.push(
                row.ok_or_else(|| internal("a team agent without a state row"))?
                    .id,
            );
        }
        Ok(ids)
    }

    async fn project(
        &mut self,
        change: &PlannedChange,
        project: &ProjectChange,
    ) -> Result<(), SyncError> {
        let team = self.team_ids(project).await?;
        if change.action == PlanAction::Create {
            self.create_project(change, project, team).await
        } else {
            self.update_project(change, project, team).await
        }
    }

    async fn create_project(
        &mut self,
        change: &PlannedChange,
        project: &ProjectChange,
        team: Vec<FogonId>,
    ) -> Result<(), SyncError> {
        let state = self.ctx.state;
        let scope = self.ctx.scope;
        let spec = ProjectSpec {
            title: project.title.clone(),
            workflow_id: project.workflow.clone(),
            repos: project.repos.clone(),
        };
        let remote = self.ctx.orchestrator.create_project(&spec).await?;
        let id = if let Some(id) = &project.state_id {
            let row = ProjectState {
                id: id.clone(),
                name: project.name.clone(),
                home_repo: project.home_repo.clone(),
                team,
                remote_id: remote.clone(),
            };
            state.update_project(scope, row).await?;
            id.clone()
        } else {
            let new = NewProject {
                name: project.name.clone(),
                home_repo: project.home_repo.clone(),
                team,
                remote_id: remote.clone(),
            };
            state.insert_project(scope, new).await?.id
        };
        self.applied.push(sync_change(
            ChangeAction::Created,
            EntityKind::Project,
            &change.subject,
            Some(id),
            Some(remote),
        ));
        Ok(())
    }

    async fn update_project(
        &mut self,
        change: &PlannedChange,
        project: &ProjectChange,
        team: Vec<FogonId>,
    ) -> Result<(), SyncError> {
        let state = self.ctx.state;
        let scope = self.ctx.scope;
        let remote = change
            .remote_id
            .clone()
            .ok_or_else(|| internal("an update without a remote ID"))?;
        let orchestrator = self.ctx.orchestrator;
        if change.fields.iter().any(|field| field.name == "title") {
            orchestrator
                .update_project_title(&remote, &project.title)
                .await?;
        }
        if project.bind_workflow {
            orchestrator
                .set_project_workflow(&remote, &project.workflow)
                .await?;
        }
        for url in &project.repos_to_add {
            orchestrator.add_project_repo(&remote, url).await?;
        }
        let row = state.project(scope, &project.name).await?;
        if let Some(row) = row
            && (row.team != team || row.home_repo != project.home_repo)
        {
            let updated = ProjectState {
                team,
                home_repo: project.home_repo.clone(),
                ..row
            };
            state.update_project(scope, updated).await?;
        }
        self.applied.push(sync_change(
            ChangeAction::Updated,
            EntityKind::Project,
            &change.subject,
            project.state_id.clone(),
            Some(remote),
        ));
        Ok(())
    }
}
