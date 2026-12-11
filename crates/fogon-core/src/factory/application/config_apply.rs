//! `fogon sync` as "apply the configuration" (D95, D134): the projects of `factory.yaml` and the
//! agent profile each one picks go to the orchestrator, the local one or a remote one, through the
//! same port. The plan, its fingerprint and the confirmation are the ones of D95; what changed is
//! what there is to plan: projects (with their repositories and key prefix) and the profile of
//! each project's agent. Nothing here does I/O: the target is a port.

use std::fmt::Write as _;
use std::hash::Hasher;

use async_trait::async_trait;

use super::harness::base_prompt;
use super::skills::{Skill, SkillError, SkillPack};
use crate::chat::control::ControlApi;
use crate::factory::domain::{AgentProfile, Factory, Project};
use crate::shared::domain::quote;
use crate::work::application::{TicketFilter, WorkError};
use crate::work::domain::{
    AgentProfile as WorkProfile, KeyPrefix, Project as WorkProject, Repo as WorkRepo,
};

/// Where the configuration is applied: the projects the orchestrator keeps.
#[async_trait]
pub trait ConfigTarget: Send + Sync {
    /// The projects the orchestrator has.
    ///
    /// # Errors
    /// [`WorkError`] when the orchestrator cannot be read.
    async fn projects(&self) -> Result<Vec<WorkProject>, WorkError>;

    /// Creates or updates a project.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when its key prefix is taken or cannot change; [`WorkError`] when
    /// the orchestrator cannot be written.
    async fn apply_project(&self, project: WorkProject) -> Result<(), WorkError>;

    /// Whether the project already has tickets: its key prefix is then fixed (`PREFIX-N` keys are
    /// in use). A target that cannot tell says no and the orchestrator refuses the change itself.
    ///
    /// # Errors
    /// [`WorkError`] when the orchestrator cannot be read.
    async fn has_tickets(&self, _project: &str) -> Result<bool, WorkError> {
        Ok(false)
    }
}

/// The control port of the app is the target of a sync: local or remote, it is the same.
#[async_trait]
impl<T: ControlApi + ?Sized> ConfigTarget for T {
    async fn projects(&self) -> Result<Vec<WorkProject>, WorkError> {
        ControlApi::projects(self).await
    }

    async fn apply_project(&self, project: WorkProject) -> Result<(), WorkError> {
        ControlApi::apply_project(self, project).await
    }

    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError> {
        let filter = TicketFilter {
            project: Some(project.to_owned()),
            status: None,
        };
        Ok(!ControlApi::tickets(self, &filter, 1).await?.is_empty())
    }
}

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

/// One thing the plan would do: put a project, with its agent profile, in the orchestrator.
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

/// The result of comparing `factory.yaml` with the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    /// Where it applies: `this machine` or the remote orchestrator's URL.
    pub destination: String,
    /// Changes, in the order apply runs them.
    pub changes: Vec<PlannedChange>,
    /// Reasons the plan cannot be applied.
    pub blockers: Vec<String>,
    /// Facts that do not block.
    pub warnings: Vec<String>,
    /// Hash of the plan: 16 lowercase hex digits.
    pub fingerprint: String,
}

/// Everything `plan_sync` reads.
pub struct SyncContext<'a> {
    /// The validated configuration.
    pub factory: &'a Factory,
    /// The orchestrator.
    pub target: &'a dyn ConfigTarget,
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
    /// Why it stopped, when it did not apply everything.
    pub failure: Option<SyncError>,
}

impl ApplyReport {
    /// The applied changes as text, one per line, then a summary.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (action, subject) in &self.changes {
            let _ = writeln!(out, "{} project {}", action.id(), safe(subject));
        }
        let _ = writeln!(out, "Applied {} changes.", self.changes.len());
        out
    }
}

/// Computes the plan.
///
/// # Errors
/// [`SyncError`] when the skill pack or the orchestrator cannot be read.
pub async fn plan_sync(ctx: &SyncContext<'_>) -> Result<SyncPlan, SyncError> {
    let skills = ctx.skills.skills()?;
    let live = ctx.target.projects().await.map_err(SyncError::Target)?;
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    let desired = desired_projects(ctx.factory, &skills, &live, &mut blockers);
    let mut changes = Vec::new();
    for project in desired {
        match live.iter().find(|existing| existing.name == project.name) {
            None => changes.push(PlannedChange {
                action: PlanAction::Create,
                subject: project.name.clone(),
                reason: format!(
                    "key {} · {}",
                    project.key_prefix.as_str(),
                    project.profile.provider
                ),
                fields: Vec::new(),
                project,
            }),
            Some(existing) => {
                // The prefix of a project with tickets cannot change: say so in the plan, not
                // as a conflict halfway through the apply.
                if existing.key_prefix != project.key_prefix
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
                let fields = differences(existing, &project);
                if !fields.is_empty() {
                    changes.push(PlannedChange {
                        action: PlanAction::Update,
                        subject: project.name.clone(),
                        reason: "differs from factory.yaml".to_owned(),
                        fields,
                        project,
                    });
                }
            }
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
    let fingerprint = fingerprint(ctx.destination, &changes);
    Ok(SyncPlan {
        destination: ctx.destination.to_owned(),
        changes,
        blockers,
        warnings,
        fingerprint,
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
    let mut report = ApplyReport {
        changes: Vec::new(),
        failure: None,
    };
    for change in plan.changes {
        match ctx.target.apply_project(change.project).await {
            Ok(()) => report.changes.push((change.action, change.subject)),
            Err(error) => {
                report.failure = Some(SyncError::Target(error));
                break;
            }
        }
    }
    Ok(report)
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
        let mut desired = work_project(factory, project, profile, prefix, skills);
        if let Some(existing) = existing {
            desired.max_concurrent_runs = existing.max_concurrent_runs;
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

fn show<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "(unset)".to_owned(), |value| value.to_string())
}

/// The owned fields that differ, as `old → new`.
fn differences(live: &WorkProject, desired: &WorkProject) -> Vec<FieldChange> {
    let mut fields = Vec::new();
    let mut push = |name: &str, old: String, new: String| {
        if old != new {
            fields.push(FieldChange {
                name: name.to_owned(),
                detail: format!("{} → {}", safe(&old), safe(&new)),
            });
        }
    };
    push(
        "key_prefix",
        live.key_prefix.as_str().to_owned(),
        desired.key_prefix.as_str().to_owned(),
    );
    let repos = |project: &WorkProject| {
        project
            .repos
            .iter()
            .map(|repo| format!("{}{}", if repo.home { "*" } else { "" }, repo.url))
            .collect::<Vec<_>>()
            .join(", ")
    };
    push("repos", repos(live), repos(desired));
    push(
        "provider",
        live.profile.provider.clone(),
        desired.profile.provider.clone(),
    );
    push(
        "model",
        show(live.profile.model.as_deref()),
        show(desired.profile.model.as_deref()),
    );
    push(
        "effort",
        show(live.profile.effort.as_deref()),
        show(desired.profile.effort.as_deref()),
    );
    push(
        "limits.minutes",
        show(live.profile.limits_minutes),
        show(desired.profile.limits_minutes),
    );
    push(
        "limits.tokens",
        show(live.profile.limits_tokens),
        show(desired.profile.limits_tokens),
    );
    if live.profile.system_prompt != desired.profile.system_prompt {
        fields.push(FieldChange {
            name: "prompt".to_owned(),
            detail: "the agent's instructions change".to_owned(),
        });
    }
    fields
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

/// Hash of the plan's canonical form: where it applies and, for every change in order, its action
/// and the full project it would put. `DefaultHasher::new()` has fixed keys, so the value is stable
/// for one Fogón build.
fn fingerprint(destination: &str, changes: &[PlannedChange]) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    let mut put = |text: &str| {
        hasher.write(&(text.len() as u64).to_le_bytes());
        hasher.write(text.as_bytes());
    };
    put(destination);
    for change in changes {
        put(change.action.id());
        put(&change.subject);
        put(&format!("{:?}", change.project));
    }
    format!("{:016x}", hasher.finish())
}

impl SyncPlan {
    /// The plan as text: the header, one line per change with the fields that differ, then
    /// blockers, warnings, the counts and the fingerprint.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!("Orchestrator: {}\n\n", safe(&self.destination));
        if self.changes.is_empty() && self.blockers.is_empty() {
            out.push_str("No changes. The orchestrator matches factory.yaml.\n");
        }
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
        if self.blockers.is_empty() {
            if !self.changes.is_empty() {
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
}
