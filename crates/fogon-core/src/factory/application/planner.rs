//! The computation behind `plan_sync`, one step per kind of entity. Harness v2 (D105): one agent
//! per project, Multica's fixed statuses, no workflow of ours.

use std::collections::{HashMap, HashSet};

use super::desired::{DesiredProjectAgent, desired_project_agent};
use super::plan::{
    AgentChange, ChangeData, FieldChange, PlanAction, PlannedChange, ProjectChange, SyncContext,
    SyncError, SyncPlan, date_of, describe_runtime, fingerprint, safe,
};
use super::runtime_resolution::{RuntimeResolution, candidate_list, resolve_runtime};
use super::sync_port::{
    AgentSpec, LiveAgent, LiveProject, LiveResource, LiveRuntime, LiveWorkflow, LiveWorkspace,
};
use crate::factory::domain::{
    AgentState, EntityKind, FogonId, Project, ProjectState, Provider, RegistryRepoState, RemoteId,
    RuntimeState, WorkflowState,
};
use crate::shared::domain::{Name, normalize_repo_url, quote};

/// What the state holds, and which live entities it does not track.
struct Known {
    agents: Vec<AgentState>,
    projects: Vec<ProjectState>,
    runtimes: Vec<RuntimeState>,
    workflows: Vec<WorkflowState>,
    registry: Vec<RegistryRepoState>,
    /// Trimmed names of live agents no state row holds.
    unmanaged_agents: HashSet<String>,
    /// Trimmed titles of live projects no state row holds.
    unmanaged_projects: HashSet<String>,
    /// Remote IDs of the tracked workflows.
    tracked_workflows: HashSet<String>,
}

/// What the state and the snapshot say about a project of `factory.yaml`.
struct ProjectFound<'a> {
    state_id: Option<FogonId>,
    live: Option<&'a LiveProject>,
}

pub(super) struct Planner<'a> {
    ctx: &'a SyncContext<'a>,
    live: LiveWorkspace,
    known: Known,
    blockers: Vec<String>,
    warnings: Vec<String>,
    registry_adds: Vec<PlannedChange>,
    agents: Vec<PlannedChange>,
    projects: Vec<PlannedChange>,
    detaches: Vec<PlannedChange>,
    workflow_forgets: Vec<PlannedChange>,
    project_archives: Vec<PlannedChange>,
    agent_archives: Vec<PlannedChange>,
    registry_removals: Vec<PlannedChange>,
}

fn field(name: &str, detail: String) -> FieldChange {
    FieldChange {
        name: name.to_owned(),
        detail,
    }
}

fn plus_list(urls: &[String]) -> String {
    urls.iter()
        .map(|url| format!("+ {}", safe(url)))
        .collect::<Vec<_>>()
        .join(", ")
}

impl<'a> Planner<'a> {
    /// Reads the pack, the state and the snapshot.
    pub(super) async fn load(ctx: &'a SyncContext<'a>) -> Result<Self, SyncError> {
        let live = ctx.orchestrator.snapshot().await?;
        let agents = ctx.state.agents(ctx.scope).await?;
        let projects = ctx.state.projects(ctx.scope).await?;
        let runtimes = ctx.state.runtimes(ctx.scope).await?;
        let workflows = ctx.state.workflows(ctx.scope).await?;
        let registry = ctx.state.registry_repos(ctx.scope).await?;

        let tracked_agents: HashSet<&str> = agents.iter().map(|r| r.remote_id.as_str()).collect();
        let tracked_workflows: HashSet<String> = workflows
            .iter()
            .map(|r| r.remote_id.as_str().to_owned())
            .collect();
        let tracked_projects: HashSet<&str> =
            projects.iter().map(|r| r.remote_id.as_str()).collect();
        let unmanaged_agents = live
            .agents
            .iter()
            .filter(|a| !tracked_agents.contains(a.id.as_str()))
            .map(|a| a.name.trim().to_owned())
            .collect();
        let unmanaged_projects = live
            .projects
            .iter()
            .filter(|p| !tracked_projects.contains(p.id.as_str()))
            .map(|p| p.title.trim().to_owned())
            .collect();
        let known = Known {
            agents,
            projects,
            runtimes,
            workflows,
            registry,
            unmanaged_agents,
            unmanaged_projects,
            tracked_workflows,
        };
        Ok(Self {
            ctx,
            live,
            known,
            blockers: Vec::new(),
            warnings: Vec::new(),
            registry_adds: Vec::new(),
            agents: Vec::new(),
            projects: Vec::new(),
            detaches: Vec::new(),
            workflow_forgets: Vec::new(),
            project_archives: Vec::new(),
            agent_archives: Vec::new(),
            registry_removals: Vec::new(),
        })
    }

    /// The snapshot this planner works on.
    pub(super) fn live(&self) -> &LiveWorkspace {
        &self.live
    }

    /// The runtime `(runtime, provider)` resolves to, or the blockers that say why not.
    pub(super) fn runtime_for(
        &mut self,
        name: &Name,
        provider: Provider,
    ) -> Result<LiveRuntime, SyncError> {
        match self.resolve_runtime(name, provider) {
            Some(live) => Ok(live),
            None => Err(SyncError::Blocked(std::mem::take(&mut self.blockers))),
        }
    }

    fn blocker(&mut self, message: String) {
        if !self.blockers.contains(&message) {
            self.blockers.push(message);
        }
    }

    fn warning(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    /// Orders the changes the way apply runs them and fingerprints the result.
    pub(super) fn finish(mut self) -> SyncPlan {
        let mut changes = Vec::new();
        changes.append(&mut self.registry_adds);
        changes.append(&mut self.agents);
        changes.append(&mut self.projects);
        changes.append(&mut self.detaches);
        changes.append(&mut self.workflow_forgets);
        changes.append(&mut self.project_archives);
        changes.append(&mut self.agent_archives);
        changes.append(&mut self.registry_removals);
        let workspace = self.ctx.factory.orchestrator().workspace().to_owned();
        let fingerprint = fingerprint(self.ctx.destination, &workspace, &changes);
        SyncPlan {
            destination: self.ctx.destination.to_owned(),
            workspace,
            changes,
            blockers: self.blockers,
            warnings: self.warnings,
            fingerprint,
        }
    }

    // ---- runtimes ------------------------------------------------------------------------------

    /// The runtime `(runtime, provider)` resolves to; `None` (with a blocker) when it does not.
    fn resolve_runtime(&mut self, name: &Name, provider: Provider) -> Option<LiveRuntime> {
        let factory = self.ctx.factory;
        let runtime = factory
            .runtimes()
            .iter()
            .find(|runtime| &runtime.name == name)?;
        let row = self.known.runtimes.iter().find(|row| &row.name == name);
        match resolve_runtime(runtime, provider, &self.live.runtimes, row) {
            RuntimeResolution::NoMachine => {
                self.blocker(format!(
                    "runtime {name} needs 'machine' in factory.yaml: the host name of its Multica daemon"
                ));
                None
            }
            RuntimeResolution::Missing { machine } => {
                self.blocker(format!(
                    "runtime {name} has no {} runtime on machine {machine} in Multica; start the Multica daemon there (multica daemon start)",
                    provider.id()
                ));
                None
            }
            RuntimeResolution::Ambiguous {
                machine,
                candidates,
            } => {
                self.blocker(format!(
                    "runtime {name} matches more than one {} runtime on machine {machine}: {}",
                    provider.id(),
                    candidate_list(&candidates)
                ));
                None
            }
            RuntimeResolution::DaemonChanged { known, live } => {
                let old = safe(&known);
                self.blocker(format!(
                    "runtime {name} now resolves to another machine (daemon {old} → {new}); check it and accept with 'fogon adopt runtime {name} {new}'",
                    new = safe(&live.daemon_id)
                ));
                None
            }
            RuntimeResolution::Resolved { live, .. } => {
                if !live.online {
                    self.warning(format!(
                        "runtime {} is offline; its agents will not run until the daemon is back",
                        quote(&live.display_name)
                    ));
                }
                Some(live)
            }
        }
    }

    // ---- agents ----------------------------------------------------------------------------------

    /// One agent per project, from the project's agent profile (D104, D105).
    pub(super) fn plan_agents(&mut self) {
        let ctx = self.ctx;
        let mut resolved: HashMap<(Name, Provider), Option<LiveRuntime>> = HashMap::new();
        let mut display_names: HashSet<String> = HashSet::new();
        for project in ctx.factory.projects() {
            let Some(profile) = ctx.factory.profile_of(project) else {
                self.blocker(format!(
                    "project {} has no agent_profile: add one to the project and declare it under agent_profiles (D105)",
                    project.name
                ));
                continue;
            };
            let desired = desired_project_agent(ctx.factory, project, profile);
            if !display_names.insert(desired.display_name.clone()) {
                self.blocker(format!(
                    "two agents of factory.yaml are named {} in Multica",
                    quote(&desired.display_name)
                ));
            }
            let key = (profile.runtime.clone(), profile.provider);
            let runtime = if let Some(found) = resolved.get(&key) {
                found.clone()
            } else {
                let found = self.resolve_runtime(&profile.runtime, profile.provider);
                resolved.insert(key, found.clone());
                found
            };
            let Some(runtime) = runtime else { continue };
            let row = self
                .known
                .agents
                .iter()
                .find(|row| row.project.as_ref() == Some(&project.name))
                .cloned();
            if row.is_none()
                && self
                    .known
                    .agents
                    .iter()
                    .any(|other| other.name == desired.name)
            {
                self.blocker(format!(
                    "the tracked agent {} of the old brigade has the name of project {}: sync archives it, then run 'fogon sync' again to create the project's agent",
                    desired.name, project.name
                ));
                continue;
            }
            self.plan_agent(&desired, &runtime, row.as_ref());
        }
    }

    /// The owned fields of `live` that differ from `spec`.
    fn agent_fields(
        &self,
        live: &LiveAgent,
        spec: &AgentSpec,
        runtime: &LiveRuntime,
    ) -> Vec<FieldChange> {
        let mut fields = Vec::new();
        if live.name != spec.name {
            let detail = format!("{} → {}", quote(&live.name), quote(&spec.name));
            fields.push(field("name", detail));
        }
        if live.description != spec.description {
            let detail = format!(
                "{} → {}",
                quote(&live.description),
                quote(&spec.description)
            );
            fields.push(field("description", detail));
        }
        if live.instructions.trim_end() != spec.instructions.trim_end() {
            let detail = format!(
                "{} bytes → {} bytes",
                live.instructions.len(),
                spec.instructions.len()
            );
            fields.push(field("instructions", detail));
        }
        if live.runtime_id != spec.runtime_id {
            let old = self
                .live
                .runtimes
                .iter()
                .find(|candidate| candidate.id == live.runtime_id)
                .map_or_else(
                    || format!("runtime {}", safe(live.runtime_id.as_str())),
                    describe_runtime,
                );
            fields.push(field(
                "runtime",
                format!("{old} → {}", describe_runtime(runtime)),
            ));
        }
        // A profile without a model never changes the agent's: the field is not owned then.
        if let Some(model) = &spec.model
            && live.model.as_ref() != Some(model)
        {
            let old = live.model.as_deref().map_or("none".to_owned(), quote);
            fields.push(field("model", format!("{old} → {}", quote(model))));
        }
        fields
    }

    fn plan_agent(
        &mut self,
        desired: &DesiredProjectAgent,
        runtime: &LiveRuntime,
        row: Option<&AgentState>,
    ) {
        let spec = AgentSpec {
            name: desired.display_name.clone(),
            description: desired.description.clone(),
            instructions: desired.instructions.clone(),
            runtime_id: runtime.id.clone(),
            model: desired.model.clone(),
        };
        let data = |state_id: Option<FogonId>| {
            ChangeData::Agent(Box::new(AgentChange {
                name: desired.name.clone(),
                project: desired.project.clone(),
                provider: desired.provider,
                runtime: desired.runtime.clone(),
                daemon_id: runtime.daemon_id.clone(),
                spec: spec.clone(),
                state_id,
            }))
        };
        let live: Option<LiveAgent> = row.and_then(|row| {
            self.live
                .agents
                .iter()
                .find(|agent| agent.id == row.remote_id)
                .cloned()
        });
        match (row, live) {
            (Some(row), Some(live)) => {
                let fields = self.agent_fields(&live, &spec, runtime);
                if !fields.is_empty() {
                    self.agents.push(PlannedChange {
                        action: PlanAction::Update,
                        kind: EntityKind::Agent,
                        subject: desired.name.to_string(),
                        reason: "owned fields differ".to_owned(),
                        fields,
                        remote_id: Some(live.id),
                        data: data(Some(row.id.clone())),
                    });
                }
            }
            (Some(row), None) => {
                let reason = format!(
                    "tracked agent {} no longer exists in Multica",
                    safe(row.remote_id.as_str())
                );
                self.create_agent(desired, reason, data(Some(row.id.clone())));
            }
            (None, _) => {
                if self.known.unmanaged_agents.contains(spec.name.trim()) {
                    self.blocker(format!(
                        "Multica already has an agent named {} that Fogón does not manage; adopt it with 'fogon adopt agent {} <id>' or rename one of them",
                        quote(&spec.name),
                        desired.name
                    ));
                    return;
                }
                self.create_agent(desired, "new in factory.yaml".to_owned(), data(None));
            }
        }
    }

    fn create_agent(&mut self, desired: &DesiredProjectAgent, reason: String, data: ChangeData) {
        self.warning(format!(
            "agent {} will be created without a custom environment or arguments; point it at its install ('fogon permissions install': CLAUDE_CONFIG_DIR and --mcp-config) with 'multica agent'",
            desired.name
        ));
        self.agents.push(PlannedChange {
            action: PlanAction::Create,
            kind: EntityKind::Agent,
            subject: desired.name.to_string(),
            reason,
            fields: Vec::new(),
            remote_id: None,
            data,
        });
    }

    /// Managed agents that are not the agent of a project of `factory.yaml` are archived: the
    /// agents of the old brigade, and the agent of a project that left. Archiving is a delete of
    /// the plan, so the human confirms it (`--confirm-deletes`); nothing archives them on its own.
    pub(super) fn plan_agent_archives(&mut self) {
        let factory = self.ctx.factory;
        for row in self.known.agents.clone() {
            let wanted = row.project.as_ref().is_some_and(|project| {
                factory
                    .projects()
                    .iter()
                    .any(|p| &p.name == project && factory.profile_of(p).is_some())
            });
            let live = self
                .live
                .agents
                .iter()
                .any(|agent| agent.id == row.remote_id);
            // An agent already archived in Multica is still planned: its state row is an orphan
            // and apply removes it without a remote call (Multica answers 409 to archiving an
            // archived agent).
            if wanted {
                continue;
            }
            let used = live
                && self.live.workflows.iter().any(|workflow| {
                    !self.known.tracked_workflows.contains(workflow.id.as_str())
                        && workflow
                            .steps
                            .iter()
                            .any(|step| step.handler.as_ref() == Some(&row.remote_id))
                });
            if used {
                self.blocker(format!(
                    "agent {} cannot be archived: a workflow that Fogón does not manage still uses it as a handler",
                    row.name
                ));
            }
            let reason = match &row.project {
                Some(project) => format!("project {project} is no longer in factory.yaml"),
                None => "agent of the old brigade: a project has one agent (D105)".to_owned(),
            };
            self.agent_archives.push(PlannedChange {
                action: PlanAction::Delete,
                kind: EntityKind::Agent,
                subject: row.name.to_string(),
                reason,
                fields: Vec::new(),
                remote_id: live.then(|| row.remote_id.clone()),
                data: ChangeData::AgentArchive {
                    name: row.name,
                    state_id: row.id,
                },
            });
        }
    }

    // ---- registry -----------------------------------------------------------------------------------

    pub(super) fn plan_registry(&mut self) {
        let factory = self.ctx.factory;
        let mut desired: Vec<String> = Vec::new();
        for project in factory.projects() {
            desired.extend(project.repos.iter().map(|repo| repo.url.clone()));
        }
        desired.extend(factory.memory_repo().map(str::to_owned));
        let mut seen: HashSet<String> = HashSet::new();
        desired.retain(|url| seen.insert(normalize_repo_url(url)));
        let live: HashSet<String> = self
            .live
            .registry
            .iter()
            .map(|entry| normalize_repo_url(&entry.url))
            .collect();
        for url in desired
            .iter()
            .filter(|u| !live.contains(&normalize_repo_url(u)))
        {
            self.registry_adds.push(PlannedChange {
                action: PlanAction::Create,
                kind: EntityKind::Repo,
                subject: url.clone(),
                reason: "missing from the workspace registry".to_owned(),
                fields: Vec::new(),
                remote_id: None,
                data: ChangeData::RegistryAdd { url: url.clone() },
            });
        }
        // Only the URLs sync added are ever removed.
        for row in &self.known.registry {
            // Only an entry byte-equal to what sync added is ever removed: a variant someone else
            // added (`…/b.git` next to `…/b`) is theirs.
            let ours_is_live = self.live.registry.iter().any(|entry| entry.url == row.url);
            if seen.contains(&normalize_repo_url(&row.url)) || !ours_is_live {
                continue;
            }
            self.registry_removals.push(PlannedChange {
                action: PlanAction::Delete,
                kind: EntityKind::Repo,
                subject: row.url.clone(),
                reason: format!("(added by fogon sync on {})", date_of(row.added_at)),
                fields: Vec::new(),
                remote_id: None,
                data: ChangeData::RegistryRemove {
                    state_id: row.id.clone(),
                    url: row.url.clone(),
                    added_at: row.added_at,
                },
            });
        }
    }

    // ---- projects ----------------------------------------------------------------------------------

    pub(super) async fn plan_projects(&mut self) -> Result<(), SyncError> {
        let ctx = self.ctx;
        if ctx.factory.projects().is_empty() {
            return Ok(());
        }
        // Projects ride on Multica's own workflow, with its fixed statuses (D105): the one the
        // workspace marks as default.
        let Some(default) = self
            .live
            .workflows
            .iter()
            .find(|workflow| workflow.is_default)
            .cloned()
        else {
            self.blocker(
                "the Multica workspace has no default workflow: projects use it for their fixed statuses (D105)"
                    .to_owned(),
            );
            return Ok(());
        };
        for project in ctx.factory.projects() {
            if ctx.factory.profile_of(project).is_none() {
                // Reported by `plan_agents`.
                continue;
            }
            self.plan_one_project(project, &default).await?;
        }
        Ok(())
    }

    async fn plan_one_project(
        &mut self,
        project: &Project,
        default: &LiveWorkflow,
    ) -> Result<(), SyncError> {
        let row = self
            .known
            .projects
            .iter()
            .find(|row| row.name == project.name)
            .cloned();
        let live_project = row.as_ref().and_then(|row| {
            self.live
                .projects
                .iter()
                .find(|live| live.id == row.remote_id)
                .cloned()
        });
        // The workflow the old brigade made for the project stays in Multica (there is no way to
        // delete one); sync only stops tracking it.
        if let Some(workflow) = row.as_ref().and_then(|row| {
            self.known
                .workflows
                .iter()
                .find(|w| w.project == row.id)
                .cloned()
        }) {
            self.forget_workflow(project, &workflow);
        }
        let found = ProjectFound {
            state_id: row.map(|row| row.id),
            live: live_project.as_ref(),
        };
        self.plan_project(project, default, found).await
    }

    fn forget_workflow(&mut self, project: &Project, workflow: &WorkflowState) {
        let live = self
            .live
            .workflows
            .iter()
            .find(|live| live.id == workflow.remote_id)
            .cloned();
        let name = live
            .as_ref()
            .map_or_else(|| safe(workflow.remote_id.as_str()), |w| quote(&w.name));
        self.warning(format!(
            "the workflow {name} that the old brigade made for project {} stays in Multica; remove it there when nothing uses it",
            project.name
        ));
        self.workflow_forgets.push(PlannedChange {
            action: PlanAction::Delete,
            kind: EntityKind::Workflow,
            subject: project.name.to_string(),
            reason: "projects use Multica's own workflow now (D105)".to_owned(),
            fields: Vec::new(),
            remote_id: live.map(|w| w.id),
            data: ChangeData::WorkflowForget {
                project: project.name.clone(),
                state_id: workflow.id.clone(),
            },
        });
    }

    async fn plan_project(
        &mut self,
        project: &Project,
        default: &LiveWorkflow,
        found: ProjectFound<'_>,
    ) -> Result<(), SyncError> {
        let repos: Vec<String> = project.repos.iter().map(|repo| repo.url.clone()).collect();
        let change = |repos_to_add: Vec<String>, bind_workflow: bool, state_id: Option<FogonId>| {
            ChangeData::Project(Box::new(ProjectChange {
                name: project.name.clone(),
                home_repo: project
                    .repos
                    .iter()
                    .find(|repo| repo.home)
                    .map_or_else(String::new, |repo| repo.url.clone()),
                team: Vec::new(),
                repos: repos.clone(),
                repos_to_add,
                title: project.name.to_string(),
                workflow: default.id.clone(),
                bind_workflow,
                state_id,
            }))
        };
        let Some(live) = found.live else {
            self.create_project(
                project,
                &repos,
                change(repos.clone(), true, found.state_id.clone()),
                found.state_id.is_some(),
            );
            return Ok(());
        };
        let resources = self.ctx.orchestrator.project_repos(&live.id).await?;
        let wanted: HashSet<String> = repos.iter().map(|url| normalize_repo_url(url)).collect();
        let present: HashSet<String> = resources
            .iter()
            .map(|resource| normalize_repo_url(&resource.url))
            .collect();
        let to_add: Vec<String> = repos
            .iter()
            .filter(|url| !present.contains(&normalize_repo_url(url)))
            .cloned()
            .collect();
        let bound = live.workflow_id.as_ref() == Some(&default.id);
        let rebind = (!bound).then_some(default.name.as_str());
        let mut fields = self.project_fields(project, live, rebind, &to_add);
        if let Some(detail) = self.team_difference(project) {
            fields.push(field("team", detail));
        }
        if !fields.is_empty() {
            let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
            let reason = format!("{} differ", names.join(", "));
            self.projects.push(PlannedChange {
                action: PlanAction::Update,
                kind: EntityKind::Project,
                subject: project.name.to_string(),
                reason,
                fields,
                remote_id: Some(live.id.clone()),
                data: change(to_add, !bound, found.state_id),
            });
        }
        self.plan_detaches(project, &live.id, resources, &wanted);
        Ok(())
    }

    fn create_project(
        &mut self,
        project: &Project,
        repos: &[String],
        data: ChangeData,
        tracked: bool,
    ) {
        let title = project.name.to_string();
        if !tracked && self.known.unmanaged_projects.contains(title.trim()) {
            self.blocker(format!(
                "Multica already has a project titled {} that Fogón does not manage; adopt it with 'fogon adopt project {} <id>' or rename one of them",
                quote(&title),
                project.name
            ));
            return;
        }
        let reason = if tracked {
            "tracked project no longer exists in Multica"
        } else {
            "new in factory.yaml"
        };
        self.projects.push(PlannedChange {
            action: PlanAction::Create,
            kind: EntityKind::Project,
            subject: title,
            reason: reason.to_owned(),
            fields: vec![field("repos", plus_list(repos))],
            remote_id: None,
            data,
        });
    }

    /// How the team the state holds for `project` differs from `factory.yaml`'s (`+ added`,
    /// `- removed`, or `reordered`); `None` when they match. Multica keeps no team, so this is
    /// state only; apply writes it before any agent is archived.
    fn team_difference(&self, project: &Project) -> Option<String> {
        let row = self
            .known
            .projects
            .iter()
            .find(|row| row.name == project.name)?;
        let tracked: Vec<String> = row
            .team
            .iter()
            .map(|id| {
                self.known
                    .agents
                    .iter()
                    .find(|agent| &agent.id == id)
                    .map_or_else(|| id.to_string(), |agent| agent.name.to_string())
            })
            .collect();
        let wanted: Vec<String> = project.team.iter().map(ToString::to_string).collect();
        if tracked == wanted {
            return None;
        }
        let mut parts: Vec<String> = wanted
            .iter()
            .filter(|name| !tracked.contains(name))
            .map(|name| format!("+ {name}"))
            .collect();
        parts.extend(
            tracked
                .iter()
                .filter(|name| !wanted.contains(name))
                .map(|name| format!("- {name}")),
        );
        if parts.is_empty() {
            parts.push("reordered".to_owned());
        }
        Some(parts.join(", "))
    }

    /// The owned fields of `live` that differ. `rebind` is the name of the workflow the project
    /// must be bound to, when it is not bound to it yet.
    fn project_fields(
        &self,
        project: &Project,
        live: &LiveProject,
        rebind: Option<&str>,
        to_add: &[String],
    ) -> Vec<FieldChange> {
        let mut fields = Vec::new();
        let title = project.name.to_string();
        if live.title.trim() != title {
            let detail = format!("{} → {}", quote(&live.title), quote(&title));
            fields.push(field("title", detail));
        }
        if let Some(name) = rebind {
            let old = live
                .workflow_id
                .as_ref()
                .and_then(|id| self.live.workflows.iter().find(|w| &w.id == id))
                .map_or_else(|| "none".to_owned(), |w| quote(&w.name));
            fields.push(field("workflow", format!("{old} → {}", quote(name))));
        }
        if !to_add.is_empty() {
            fields.push(field("repos", plus_list(to_add)));
        }
        fields
    }

    /// A `github_repo` resource whose URL is not listed is detached, as a delete.
    fn plan_detaches(
        &mut self,
        project: &Project,
        project_remote_id: &RemoteId,
        resources: Vec<LiveResource>,
        wanted: &HashSet<String>,
    ) {
        for resource in resources {
            if wanted.contains(&normalize_repo_url(&resource.url)) {
                continue;
            }
            self.detaches.push(PlannedChange {
                action: PlanAction::Delete,
                kind: EntityKind::Repo,
                subject: resource.url.clone(),
                reason: "not in projects[].repos".to_owned(),
                fields: Vec::new(),
                remote_id: Some(resource.id.clone()),
                data: ChangeData::DetachRepo {
                    project: project.name.clone(),
                    project_remote_id: project_remote_id.clone(),
                    resource_id: resource.id,
                    url: resource.url,
                },
            });
        }
    }

    /// Managed projects that left `factory.yaml` are archived.
    pub(super) fn plan_project_archives(&mut self) {
        let factory = self.ctx.factory;
        for row in &self.known.projects {
            let listed = factory.projects().iter().any(|p| p.name == row.name);
            let live = self.live.projects.iter().any(|p| p.id == row.remote_id);
            if listed || !live {
                continue;
            }
            self.project_archives.push(PlannedChange {
                action: PlanAction::Delete,
                kind: EntityKind::Project,
                subject: row.name.to_string(),
                reason: "no longer in factory.yaml".to_owned(),
                fields: Vec::new(),
                remote_id: Some(row.remote_id.clone()),
                data: ChangeData::ProjectArchive {
                    name: row.name.clone(),
                    state_id: row.id.clone(),
                },
            });
        }
    }
}
