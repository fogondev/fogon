//! `fogon sync` as "apply the configuration" (D95, D134, D139): the projects of `factory.yaml` and
//! the agent profile each one picks go to the orchestrator, the local one or a remote one, through
//! the same port as `fogon apply`. The legacy definitions (`projects:`, `agent_profiles:` and the
//! folder projects, D94) are converted into the declarative model of [`super::apply`]: one agent
//! per legacy profile in use, each project with that agent as its default and assigned, and the
//! plan, its order, its fingerprint and the apply are the ones of `fogon apply`. Nothing here does
//! I/O: the target is a port.
//!
//! What sync owns, while `agent_profiles` exist (D139):
//!
//! - of a project: its repositories, key prefix and rendered system prompt (D133).
//! - of an agent a project uses as its default: the provider, model, effort and limits of the
//!   legacy profile. Its instructions, skills, `talk` and `max_parallel_runs` are the app's and
//!   sync never touches them; agents and assignments it did not make are left alone.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::apply::{
    DeclAction, DeclPlan, DeclarativeTarget, Declared, DeclaredAgent, DeclaredProject, SyncOverlay,
    execute_plan, plan_declared_with,
};
use super::harness::base_prompt;
use super::skills::{Skill, SkillError, SkillPack};
use crate::factory::domain::{AgentProfile, Factory, HarnessProfile, Project};
use crate::shared::domain::quote;
use crate::work::application::WorkError;
use crate::work::domain::{
    Agent, AgentName, AgentProfile as WorkProfile, KeyPrefix, Project as WorkProject,
    Repo as WorkRepo, WorkspaceName,
};

/// Why a sync use case failed. Messages are one line and never hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// `factory.yaml` cannot be used for sync.
    #[error("{0}")]
    Config(String),
    /// The orchestrator failed.
    #[error("the orchestrator failed: {0}")]
    Target(WorkError),
    /// The plan has blockers.
    #[error("the plan is blocked: {}", .0.join("; "))]
    Blocked(Vec<String>),
    /// The fingerprint given is not the plan's.
    #[error(
        "the plan changed since it was reviewed (expected {expected}, now {current}); run 'fogon sync' again (a plan from another Fogón version never matches)"
    )]
    FingerprintMismatch {
        /// What the human gave.
        expected: String,
        /// What the plan is now.
        current: String,
    },
}

impl From<SkillError> for SyncError {
    fn from(error: SkillError) -> Self {
        Self::Config(error.to_string())
    }
}

/// What a change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAction {
    /// The orchestrator does not have the project.
    Create,
    /// The orchestrator has it and something differs.
    Update,
}

impl PlanAction {
    /// Stable text id: `create` or `update`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
        }
    }
}

/// One owned field that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    /// Field name.
    pub name: String,
    /// `old → new`.
    pub detail: String,
}

/// One thing the plan would do to a project: put it, with its agent profile, in the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedChange {
    /// What it does.
    pub action: PlanAction,
    /// The project's name.
    pub subject: String,
    /// Why.
    pub reason: String,
    /// For an update, the fields that differ.
    pub fields: Vec<FieldChange>,
    /// The project as the orchestrator will keep it.
    pub project: WorkProject,
}

impl PlannedChange {
    /// The reason and, for an update, the fields that differ, on one line.
    #[must_use]
    pub fn detail(&self) -> String {
        let mut text = self.reason.clone();
        for field in &self.fields {
            let _ = write!(text, "; {}: {}", field.name, field.detail);
        }
        text
    }
}

/// One thing the plan would do to an agent or to an assignment of an agent to a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChange {
    /// What it does.
    pub action: DeclAction,
    /// `agent` or `assignment`.
    pub kind: &'static str,
    /// What it is about.
    pub subject: String,
    /// For an update, the fields that differ; a short reason otherwise.
    pub fields: Vec<FieldChange>,
}

impl AgentChange {
    /// The verb in the plan's text: `create`, `update`, `assign`, `set` or `unassign`.
    #[must_use]
    pub fn verb(&self) -> &'static str {
        match self.action {
            DeclAction::Create => "create",
            DeclAction::Update => "update",
            DeclAction::Assign => "assign",
            DeclAction::SetDefault => "set",
            DeclAction::Unassign => "unassign",
        }
    }

    /// The verb and the fields that differ, on one line.
    #[must_use]
    pub fn detail(&self) -> String {
        let mut text = self.verb().to_owned();
        for field in &self.fields {
            let _ = write!(text, "; {}: {}", field.name, field.detail);
        }
        text
    }
}

/// The result of comparing `factory.yaml` with the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    /// Where it applies: `this machine` or the remote orchestrator's URL.
    pub destination: String,
    /// The changes to projects, by name.
    pub changes: Vec<PlannedChange>,
    /// The changes to agents and to what is assigned to a project, in the order apply runs them.
    pub agent_changes: Vec<AgentChange>,
    /// Reasons the plan cannot be applied.
    pub blockers: Vec<String>,
    /// Facts that do not block.
    pub warnings: Vec<String>,
    /// Facts the human should read: the deprecation of `agent_profiles` (D139).
    pub notes: Vec<String>,
    /// Hash of the plan: 16 lowercase hex digits.
    pub fingerprint: String,
    /// The whole plan, as `fogon apply` runs it.
    ordered: DeclPlan,
}

impl SyncPlan {
    /// Nothing to apply.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.agent_changes.is_empty()
    }
}

/// Everything `plan_sync` reads.
pub struct SyncContext<'a> {
    /// The validated configuration.
    pub factory: &'a Factory,
    /// The orchestrator.
    pub target: &'a dyn DeclarativeTarget,
    /// Where it is, for the plan's header.
    pub destination: &'a str,
    /// The skill pack of the build: the `guided` harness profile lists its skills in the prompt.
    pub skills: &'a dyn SkillPack,
}

/// What an apply did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    /// The projects that were applied, in order, with what was done.
    pub changes: Vec<(PlanAction, String)>,
    /// Every change that was applied (agents and assignments too), one line each, in order.
    pub lines: Vec<String>,
    /// Every change that was applied, in order: what, of which kind (`project`, `agent` or
    /// `assignment`) and about what.
    pub applied: Vec<(DeclAction, &'static str, String)>,
    /// Why it stopped, when it did not apply everything.
    pub failure: Option<SyncError>,
}

impl ApplyReport {
    /// Nothing was applied: no project, agent or assignment changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty()
    }

    /// The applied changes as text, one per line, then a summary.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "Applied {} changes.", self.lines.len());
        out
    }
}

/// Computes the plan.
///
/// # Errors
/// [`SyncError`] when the skill pack or the orchestrator cannot be read.
#[allow(clippy::too_many_lines)] // legacy to declarative, then the plan, then its two views
pub async fn plan_sync(ctx: &SyncContext<'_>) -> Result<SyncPlan, SyncError> {
    let skills = ctx.skills.skills()?;
    let live = ctx.target.projects().await.map_err(SyncError::Target)?;
    let live_agents = ctx.target.agents().await.map_err(SyncError::Target)?;
    let mut blockers = Vec::new();
    let mut warnings = repo_drift(ctx.factory, &live);
    let desired = desired_projects(ctx.factory, &skills, &live, &mut blockers);

    // The legacy definitions as the declarative model: the agents (one per legacy profile in use)
    // and each project with its default agent.
    let mut legacy: BTreeMap<AgentName, (WorkProfile, String)> = BTreeMap::new();
    // A legacy profile that runs guided hands that to its agent, so `fogon export` (the migration
    // path) keeps it once the profile is gone; lean is what an agent without a harness gets anyway.
    let mut legacy_harness: BTreeMap<AgentName, &'static str> = BTreeMap::new();
    let mut declared_projects = Vec::new();
    let mut overlay = SyncOverlay::default();
    for project in desired {
        let existing = live.iter().find(|other| other.name == project.name);
        // The prefix of a project with tickets cannot change: say so in the plan, not as a
        // conflict halfway through the apply.
        if let Some(existing) = existing
            && existing.key_prefix != project.key_prefix
            && ctx
                .target
                .has_tickets(&project.name)
                .await
                .map_err(SyncError::Target)?
        {
            blockers.push(format!(
                "project {} has tickets, so its key prefix cannot change from {} to {}: set key_prefix back to {} or remove it from factory.yaml",
                safe(&project.name),
                existing.key_prefix.as_str(),
                project.key_prefix.as_str(),
                existing.key_prefix.as_str()
            ));
            continue;
        }
        let agent = existing
            .and_then(|existing| existing.default_agent.clone())
            .unwrap_or_else(|| legacy_agent_name(&profile_name_of(ctx.factory, &project.name)));
        let fields = legacy_fields(&project.profile);
        match legacy.get(&agent) {
            Some((other, owner)) if *other != fields => {
                blockers.push(format!(
                    "agent {agent} is the default agent of projects {} and {}, which use different agent profiles in factory.yaml: give them separate agents with `fogon apply`",
                    safe(owner),
                    safe(&project.name)
                ));
                continue;
            }
            Some(_) => {}
            None => {
                legacy.insert(agent.clone(), (fields, project.name.clone()));
                let guided = ctx
                    .factory
                    .projects()
                    .iter()
                    .find(|listed| listed.name.as_str() == project.name)
                    .and_then(|listed| ctx.factory.profile_of(listed))
                    .is_some_and(|profile| profile.harness == HarnessProfile::Guided);
                if guided {
                    legacy_harness.insert(agent.clone(), HarnessProfile::Guided.id());
                }
            }
        }
        // The harness of the agent that will run the project wins over the legacy profile's.
        let agent_harness = live_agents
            .iter()
            .find(|candidate| candidate.name == agent)
            .and_then(|candidate| candidate.harness.as_deref())
            .and_then(HarnessProfile::parse);
        let prompt = agent_harness
            .and_then(|harness| {
                let listed = ctx
                    .factory
                    .projects()
                    .iter()
                    .find(|listed| listed.name.as_str() == project.name)?;
                let mut profile = ctx.factory.profile_of(listed)?.clone();
                profile.harness = harness;
                Some(base_prompt(
                    listed,
                    &profile,
                    &ctx.factory.human().language,
                    &skills,
                ))
            })
            .or_else(|| project.profile.system_prompt.clone())
            .unwrap_or_default();
        overlay.prompts.insert(project.name.clone(), prompt);
        declared_projects.push(DeclaredProject {
            name: project.name.clone(),
            key_prefix: project.key_prefix.clone(),
            repos: project.repos.clone(),
            max_concurrent_runs: Some(project.max_concurrent_runs),
            default_agent: Some(agent),
            agents: None,
            guardrails: None,
        });
    }
    let declared = Declared {
        workspace: WorkspaceName::default(),
        agents: legacy
            .iter()
            .map(|(name, (fields, _))| {
                let mut agent =
                    declared_agent(name, fields, live_agents.iter().find(|a| a.name == *name));
                if agent.harness.is_none() {
                    agent.harness = legacy_harness.get(name).map(|id| (*id).to_owned());
                }
                agent
            })
            .collect(),
        projects: declared_projects,
        triggers: Vec::new(),
    };
    let ordered = plan_declared_with(&declared, ctx.target, ctx.destination, &overlay)
        .await
        .map_err(|error| match error {
            super::apply::DeclError::Target(error) => SyncError::Target(error),
            other => SyncError::Config(other.to_string()),
        })?;
    blockers.extend(ordered.blockers.iter().cloned());

    let mut changes = Vec::new();
    let mut agent_changes = Vec::new();
    for change in &ordered.changes {
        if let Some(project) = change.project() {
            let (action, reason) = match change.action {
                DeclAction::Create => (
                    PlanAction::Create,
                    format!(
                        "key {} · {}",
                        project.key_prefix.as_str(),
                        project.profile.provider
                    ),
                ),
                _ => (PlanAction::Update, "differs from factory.yaml".to_owned()),
            };
            changes.push(PlannedChange {
                action,
                subject: change.subject.clone(),
                reason,
                fields: if action == PlanAction::Update {
                    change.fields.clone()
                } else {
                    Vec::new()
                },
                project: project.clone(),
            });
        } else {
            agent_changes.push(AgentChange {
                action: change.action,
                kind: change.kind,
                subject: change.subject.clone(),
                fields: change.fields.clone(),
            });
        }
    }
    for existing in &live {
        if !ctx
            .factory
            .projects()
            .iter()
            .any(|project| project.name.as_str() == existing.name)
        {
            warnings.push(format!(
                "project {} is in the orchestrator and not in factory.yaml; it is left as it is",
                safe(&existing.name)
            ));
        }
    }
    let notes = if legacy.is_empty() {
        Vec::new()
    } else {
        let names: Vec<String> = legacy.keys().map(ToString::to_string).collect();
        vec![format!(
            "agent_profiles in factory.yaml are deprecated (D139): run `fogon export` and remove them; until then sync overwrites these fields of: {} (provider, model, effort, limits)",
            names.join(", ")
        )]
    };
    Ok(SyncPlan {
        destination: ctx.destination.to_owned(),
        changes,
        agent_changes,
        blockers,
        warnings,
        notes,
        fingerprint: ordered.fingerprint.clone(),
        ordered,
    })
}

/// Applies the plan the human reviewed: it is recomputed, and nothing is written unless it has
/// no blockers and its fingerprint is `expected`. The first failure stops it; the report then says
/// what was applied and why it stopped.
///
/// # Errors
/// [`SyncError`] when the plan cannot be computed or is refused; nothing was changed.
pub async fn apply_sync(ctx: &SyncContext<'_>, expected: &str) -> Result<ApplyReport, SyncError> {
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
    let done = execute_plan(plan.ordered, ctx.target).await;
    let mut report = ApplyReport {
        changes: Vec::new(),
        lines: Vec::new(),
        applied: Vec::new(),
        failure: done.failure.map(|error| match error {
            super::apply::DeclError::Target(error) => SyncError::Target(error),
            other => SyncError::Config(other.to_string()),
        }),
    };
    for (action, kind, subject) in done.done {
        report.applied.push((action, kind, subject.clone()));
        let verb = AgentChange {
            action,
            kind,
            subject: String::new(),
            fields: Vec::new(),
        }
        .verb();
        if kind == "project" {
            let plan_action = if action == DeclAction::Create {
                PlanAction::Create
            } else {
                PlanAction::Update
            };
            report
                .lines
                .push(format!("{verb} project {}", safe(&subject)));
            report.changes.push((plan_action, subject));
        } else if kind == "agent" {
            report
                .lines
                .push(format!("{verb} agent {}", safe(&subject)));
        } else {
            report.lines.push(format!("{verb} {}", safe(&subject)));
        }
    }
    Ok(report)
}

/// The name of the factory profile a project picks.
fn profile_name_of(factory: &Factory, project: &str) -> String {
    factory
        .projects()
        .iter()
        .find(|candidate| candidate.name.as_str() == project)
        .map_or_default(|candidate| candidate.agent_profile.to_string())
}

/// The agent a legacy profile becomes: its name made valid (lowercase, every other character
/// turned into `-`, starting with `p-` when it does not begin with a letter, at most 32
/// characters). A project that already has a default agent keeps it instead.
fn legacy_agent_name(profile: &str) -> AgentName {
    let mut name: String = profile
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name.insert_str(0, "p-");
    }
    name.truncate(32);
    AgentName::new(&name).unwrap_or_else(|_| {
        AgentName::new("default").unwrap_or_else(|_| unreachable!("`default` is a valid name"))
    })
}

/// The fields of a project's profile that sync owns on its default agent.
fn legacy_fields(profile: &WorkProfile) -> WorkProfile {
    let mut fields = WorkProfile::new(&profile.provider);
    fields.model.clone_from(&profile.model);
    fields.effort.clone_from(&profile.effort);
    fields.limits_minutes = profile.limits_minutes;
    fields.limits_tokens = profile.limits_tokens;
    fields
}

/// The agent as sync declares it: what exists with the legacy fields of its profile on top (the
/// instructions, skills, `talk` and `max_parallel_runs` stay the orchestrator's), or a new agent
/// of the generic template with only those fields.
fn declared_agent(name: &AgentName, fields: &WorkProfile, live: Option<&Agent>) -> DeclaredAgent {
    let mut declared = live.map_or_else(
        || DeclaredAgent {
            name: name.clone(),
            template: None,
            instructions: String::new(),
            profile: WorkProfile::new(&fields.provider),
            skills: Vec::new(),
            max_parallel_runs: None,
            talk: crate::work::domain::TalkConfig::default(),
            guardrails: crate::work::domain::Guardrails::default(),
            sandbox_image: None,
            mcp_servers: Vec::new(),
            harness: None,
            can_create: None,
        },
        |agent| DeclaredAgent {
            name: agent.name.clone(),
            template: agent.template.clone(),
            instructions: agent.instructions.clone(),
            profile: agent.profile.clone(),
            skills: agent.skills.clone(),
            max_parallel_runs: agent.max_parallel_runs,
            talk: agent.talk.clone(),
            guardrails: agent.guardrails.clone(),
            sandbox_image: agent.sandbox_image.clone(),
            mcp_servers: agent.mcp_servers.clone(),
            harness: agent.harness.clone(),
            can_create: agent.can_create,
        },
    );
    declared.profile.provider.clone_from(&fields.provider);
    declared.profile.model.clone_from(&fields.model);
    declared.profile.effort.clone_from(&fields.effort);
    declared.profile.limits_minutes = fields.limits_minutes;
    declared.profile.limits_tokens = fields.limits_tokens;
    declared.profile.system_prompt = None;
    declared
}

/// The projects `factory` wants in the orchestrator, with the prefix, the repositories and the
/// profile of their agent. What the orchestrator already has and the file does not set
/// (`max_concurrent_runs`, `label`, `retry_lost`) is kept. A prefix the file does not set is made
/// from the name, with a digit when another project has it.
pub fn desired_projects(
    factory: &Factory,
    skills: &[Skill],
    live: &[WorkProject],
    blockers: &mut Vec<String>,
) -> Vec<WorkProject> {
    let mut taken: Vec<String> = factory
        .projects()
        .iter()
        .filter_map(|project| factory.key_prefix(&project.name).map(str::to_owned))
        .collect();
    let mut out: Vec<WorkProject> = Vec::new();
    for project in factory.projects() {
        let Some(profile) = factory.profile_of(project) else {
            blockers.push(format!(
                "project {} names an agent profile that does not exist",
                project.name
            ));
            continue;
        };
        let existing = live
            .iter()
            .find(|other| other.name == project.name.as_str());
        let Some(prefix) = key_prefix_of(factory, project, existing, &mut taken) else {
            blockers.push(format!(
                "project {} has no usable key prefix: set key_prefix (2 to 6 characters of A-Z and 0-9)",
                project.name
            ));
            continue;
        };
        if let Some(owner) = live
            .iter()
            .find(|other| other.key_prefix == prefix && other.name != project.name.as_str())
        {
            blockers.push(format!(
                "key prefix {} of project {} is used by project {} in the orchestrator",
                prefix.as_str(),
                project.name,
                safe(&owner.name)
            ));
            continue;
        }
        // The repositories of a project opened from a folder are the orchestrator's once it has
        // the project: `.fogon/project.yaml` only seeded them (D151), and a later edit never
        // overwrites them (`repo_drift` warns about it).
        let seeded;
        let project = match existing {
            Some(existing) if factory.is_folder_project(project.name.as_str()) => {
                let mut kept = project.clone();
                kept.repos = existing
                    .repos
                    .iter()
                    .map(|repo| crate::factory::domain::Repo {
                        url: repo.url.clone(),
                        home: repo.home,
                    })
                    .collect();
                seeded = kept;
                &seeded
            }
            _ => project,
        };
        let mut desired = work_project(factory, project, profile, prefix, skills);
        if let Some(existing) = existing {
            desired.max_concurrent_runs = existing.max_concurrent_runs;
            desired.guardrails = existing.guardrails.clone();
            desired.profile.label.clone_from(&existing.profile.label);
            desired
                .profile
                .runtime
                .clone_from(&existing.profile.runtime);
            desired.profile.retry_lost = existing.profile.retry_lost;
        }
        out.push(desired);
    }
    out
}

/// The projects opened from a folder whose `.fogon/project.yaml` lists other repositories than the
/// orchestrator has, one line each (D151): the orchestrator's stay, and sync never overwrites them.
fn repo_drift(factory: &Factory, live: &[WorkProject]) -> Vec<String> {
    let key = |url: &str, home: bool| (url.to_owned(), home);
    factory
        .projects()
        .iter()
        .filter(|project| factory.is_folder_project(project.name.as_str()))
        .filter_map(|project| {
            let existing = live
                .iter()
                .find(|other| other.name == project.name.as_str())?;
            let mut file: Vec<_> = project.repos.iter().map(|r| key(&r.url, r.home)).collect();
            let mut orchestrator: Vec<_> =
                existing.repos.iter().map(|r| key(&r.url, r.home)).collect();
            file.sort();
            orchestrator.sort();
            (file != orchestrator).then(|| {
                format!(
                    "project {} lists other repositories in its .fogon/project.yaml than the orchestrator has; the orchestrator's stay (the file only seeds them when the project is added): change them with `fogon apply` or the app",
                    safe(&existing.name)
                )
            })
        })
        .collect()
}

/// The prefix a project keeps: the one the file sets, the one the orchestrator already gave it
/// (it cannot change once there are tickets), or one made from its name.
fn key_prefix_of(
    factory: &Factory,
    project: &Project,
    existing: Option<&WorkProject>,
    taken: &mut Vec<String>,
) -> Option<KeyPrefix> {
    if let Some(explicit) = factory.key_prefix(&project.name) {
        return KeyPrefix::new(explicit).ok();
    }
    if let Some(existing) = existing {
        return Some(existing.key_prefix.clone());
    }
    let base = KeyPrefix::from_name(project.name.as_str()).ok()?;
    let mut prefix = base.as_str().to_owned();
    let mut n = 2;
    while taken.contains(&prefix) {
        prefix = format!("{}{n}", &base.as_str()[..base.as_str().len().min(5)]);
        n += 1;
    }
    taken.push(prefix.clone());
    KeyPrefix::new(&prefix).ok()
}

fn work_project(
    factory: &Factory,
    project: &Project,
    profile: &AgentProfile,
    key_prefix: KeyPrefix,
    skills: &[Skill],
) -> WorkProject {
    let mut work_profile = WorkProfile::new(profile.provider.id());
    work_profile.limits_minutes = profile
        .limits
        .and_then(|limits| limits.minutes)
        .and_then(|minutes| u32::try_from(minutes).ok());
    work_profile.limits_tokens = profile.limits.and_then(|limits| limits.tokens);
    work_profile.model.clone_from(&profile.model);
    work_profile.effort = profile.effort.map(|level| level.id().to_owned());
    work_profile.system_prompt = Some(base_prompt(
        project,
        profile,
        &factory.human().language,
        skills,
    ));
    let mut work = WorkProject::new(project.name.as_str(), key_prefix, work_profile);
    work.repos = project
        .repos
        .iter()
        .map(|repo| WorkRepo {
            url: repo.url.clone(),
            home: repo.home,
        })
        .collect();
    work
}

/// Text from outside, safe for a message: as is when it holds nothing a terminal could act on,
/// quoted otherwise.
pub(crate) fn safe(text: &str) -> String {
    let plain = text.chars().count() <= 256
        && text.chars().all(|c| {
            !c.is_control() && !crate::shared::domain::is_cf(c) && !matches!(c, '"' | '\\')
        });
    if plain { text.to_owned() } else { quote(text) }
}

impl SyncPlan {
    /// The plan as text: the header, the agents, one line per project change with the fields that
    /// differ, the assignments, then blockers, warnings, notes, the counts and the fingerprint.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!("Orchestrator: {}\n\n", safe(&self.destination));
        if self.is_empty() && self.blockers.is_empty() {
            out.push_str("No changes. The orchestrator matches factory.yaml.\n");
        }
        self.render_group(&mut out, "agent", "Agents");
        if !self.changes.is_empty() {
            out.push_str("Projects\n");
        }
        for change in &self.changes {
            let (symbol, verb) = match change.action {
                PlanAction::Create => ('+', "create"),
                PlanAction::Update => ('~', "update"),
            };
            let subject = format!("{symbol} {verb} {}", safe(&change.subject));
            let _ = writeln!(out, "  {subject:<38}  {}", change.reason);
            for field in &change.fields {
                let _ = writeln!(out, "      {}: {}", field.name, field.detail);
            }
        }
        self.render_group(&mut out, "assignment", "Assignments");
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
        if !self.notes.is_empty() {
            out.push_str("\nNotes\n");
            for note in &self.notes {
                let _ = writeln!(out, "  ! {note}");
            }
        }
        out.push('\n');
        if !self.changes.is_empty() {
            let creates = self
                .changes
                .iter()
                .filter(|change| change.action == PlanAction::Create)
                .count();
            let _ = writeln!(
                out,
                "Plan: {creates} to create, {} to update.",
                self.changes.len() - creates
            );
        }
        if !self.agent_changes.is_empty() {
            let _ = writeln!(
                out,
                "Agents and assignments: {} changes.",
                self.agent_changes.len()
            );
        }
        if self.blockers.is_empty() {
            if !self.is_empty() {
                let _ = writeln!(out, "Plan fingerprint: {}", self.fingerprint);
                let _ = writeln!(
                    out,
                    "Apply it with: fogon sync --apply {}",
                    self.fingerprint
                );
            }
        } else {
            out.push_str("The plan has blockers: fix them and run 'fogon sync' again.\n");
        }
        out
    }

    fn render_group(&self, out: &mut String, kind: &str, title: &str) {
        let group: Vec<&AgentChange> = self
            .agent_changes
            .iter()
            .filter(|change| change.kind == kind)
            .collect();
        if group.is_empty() {
            return;
        }
        let _ = writeln!(out, "{title}");
        for change in group {
            let symbol = match change.action {
                DeclAction::Create | DeclAction::Assign => '+',
                DeclAction::Update | DeclAction::SetDefault => '~',
                DeclAction::Unassign => '-',
            };
            let _ = writeln!(
                out,
                "  {symbol} {} {}",
                change.verb(),
                safe(&change.subject)
            );
            for field in &change.fields {
                let _ = writeln!(out, "      {}: {}", field.name, field.detail);
            }
        }
        out.push('\n');
    }
}
