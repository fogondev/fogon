//! The types of a sync plan and `plan_sync`, which computes it by comparing `factory.yaml`, the
//! brigade pack, the state and a live snapshot. Nothing here writes anywhere.

use std::hash::Hasher;

use super::desired::DesiredWorkflow;
use super::pack::{BrigadePack, PackError};
use super::planner::Planner;
use super::ports::OrchestratorError;
use super::state_store::{StateError, StateStore};
use super::sync_port::{AgentSpec, LiveRuntime, NewStatus, OrchestratorSync};
use crate::factory::domain::{
    EntityKind, Factory, FogonId, InvalidStateValue, Provider, RemoteId, Role, StateScope,
    Timestamp,
};
use crate::shared::domain::{Name, is_cf, quote};

/// Why a sync use case failed. Messages are one line and never hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// `factory.yaml` cannot be used for sync.
    #[error("{0}")]
    Config(String),
    /// The brigade pack cannot be read.
    #[error(transparent)]
    Pack(#[from] PackError),
    /// The state store failed.
    #[error(transparent)]
    State(#[from] StateError),
    /// The orchestrator failed.
    #[error(transparent)]
    Orchestrator(#[from] OrchestratorError),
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
    /// The plan deletes and `--confirm-deletes` was not given.
    #[error("the plan deletes {0} entities; review them and add --confirm-deletes")]
    DeletesNotConfirmed(usize),
    /// `adopt` or `forget` refused.
    #[error("{0}")]
    Adopt(String),
}

impl From<InvalidStateValue> for SyncError {
    fn from(error: InvalidStateValue) -> Self {
        Self::Config(error.to_string())
    }
}

/// The scope of the state for a destination and a workspace: `multica:<destination>/<workspace>`.
///
/// # Errors
/// When the result is not a valid scope.
pub fn sync_scope(destination: &str, workspace: &str) -> Result<StateScope, InvalidStateValue> {
    StateScope::new(format!("multica:{destination}/{workspace}"))
}

/// What a change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAction {
    /// Create in the orchestrator.
    Create,
    /// Update in the orchestrator.
    Update,
    /// Archive, detach or remove.
    Delete,
}

impl PlanAction {
    /// Stable text id: `create`, `update` or `delete`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

/// One owned field that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    /// Field name.
    pub name: String,
    /// `old → new`, with text from the orchestrator already quoted.
    pub detail: String,
}

/// Everything apply needs for a change of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChange {
    /// Fogón name.
    pub name: Name,
    /// Role.
    pub role: Role,
    /// Provider.
    pub provider: Provider,
    /// Runtime name in `factory.yaml`.
    pub runtime: Name,
    /// Daemon the runtime resolved to (recorded in the runtime row).
    pub daemon_id: String,
    /// The fields sync sends.
    pub spec: AgentSpec,
    /// The tracked row, when the agent is tracked.
    pub state_id: Option<FogonId>,
}

/// Everything apply needs for a change of a workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowChange {
    /// The project it belongs to.
    pub project: Name,
    /// The rendered workflow; handlers are agent names until apply knows their IDs.
    pub desired: DesiredWorkflow,
    /// The tracked row, when the workflow is tracked.
    pub state_id: Option<FogonId>,
}

/// Everything apply needs for a change of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectChange {
    /// Fogón name (and title).
    pub name: Name,
    /// URL of the home repository.
    pub home_repo: String,
    /// Team agent names.
    pub team: Vec<Name>,
    /// Every URL the project should have as `github_repo` resources.
    pub repos: Vec<String>,
    /// The URLs to attach.
    pub repos_to_add: Vec<String>,
    /// The title the project should have.
    pub title: String,
    /// Whether the project must be (re)bound to its workflow.
    pub bind_workflow: bool,
    /// The tracked row, when the project is tracked.
    pub state_id: Option<FogonId>,
}

/// The data of a change, typed, so apply needs nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeData {
    /// Create a status.
    Status(NewStatus),
    /// Add a URL to the registry.
    RegistryAdd {
        /// The URL as written in `factory.yaml`.
        url: String,
    },
    /// Remove a URL sync added from the registry.
    RegistryRemove {
        /// Its state row.
        state_id: FogonId,
        /// The URL as stored.
        url: String,
        /// When sync added it.
        added_at: Timestamp,
    },
    /// Create or update an agent.
    Agent(Box<AgentChange>),
    /// Archive an agent.
    AgentArchive {
        /// Fogón name.
        name: Name,
        /// Its state row.
        state_id: FogonId,
    },
    /// Create or update a workflow.
    Workflow(Box<WorkflowChange>),
    /// Create or update a project.
    Project(Box<ProjectChange>),
    /// Archive a project.
    ProjectArchive {
        /// Fogón name.
        name: Name,
        /// Its state row.
        state_id: FogonId,
    },
    /// Detach a `github_repo` resource from a project.
    DetachRepo {
        /// Fogón name of the project.
        project: Name,
        /// The project in the orchestrator.
        project_remote_id: RemoteId,
        /// The resource.
        resource_id: RemoteId,
        /// Its URL as the orchestrator holds it.
        url: String,
    },
}

/// One thing the plan would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedChange {
    /// What it does.
    pub action: PlanAction,
    /// To which kind of entity.
    pub kind: EntityKind,
    /// The name, URL or key it is about.
    pub subject: String,
    /// Why.
    pub reason: String,
    /// For updates, the owned fields that differ.
    pub fields: Vec<FieldChange>,
    /// The entity in the orchestrator, when it exists.
    pub remote_id: Option<RemoteId>,
    /// What apply needs.
    pub data: ChangeData,
}

/// The result of comparing `factory.yaml` with the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    /// The orchestrator's destination (host and explicit port).
    pub destination: String,
    /// The workspace slug.
    pub workspace: String,
    /// Changes, in the order apply runs them.
    pub changes: Vec<PlannedChange>,
    /// Reasons the plan cannot be applied.
    pub blockers: Vec<String>,
    /// Facts that do not block.
    pub warnings: Vec<String>,
    /// Hash of the plan: 16 lowercase hex digits.
    pub fingerprint: String,
}

impl SyncPlan {
    /// How many changes delete something.
    #[must_use]
    pub fn delete_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|change| change.action == PlanAction::Delete)
            .count()
    }
}

/// Everything `plan_sync` reads.
pub struct SyncContext<'a> {
    /// The validated configuration.
    pub factory: &'a Factory,
    /// The brigade pack.
    pub pack: &'a dyn BrigadePack,
    /// The state.
    pub state: &'a dyn StateStore,
    /// The orchestrator.
    pub orchestrator: &'a dyn OrchestratorSync,
    /// Host (and explicit port) of the orchestrator.
    pub destination: &'a str,
    /// The scope of the state.
    pub scope: &'a StateScope,
}

/// Computes the plan.
///
/// # Errors
/// [`SyncError`] when the pack, the state or the orchestrator cannot be read.
pub async fn plan_sync(ctx: &SyncContext<'_>) -> Result<SyncPlan, SyncError> {
    let mut planner = Planner::load(ctx).await?;
    planner.check_memory_repo();
    planner.plan_agents()?;
    planner.plan_agent_archives();
    planner.plan_statuses();
    planner.plan_registry();
    planner.plan_projects().await?;
    planner.plan_project_archives();
    Ok(planner.finish())
}

/// Text from outside, safe for a message: as is when it holds nothing a terminal could act on,
/// quoted otherwise.
pub(crate) fn safe(text: &str) -> String {
    let plain = text.chars().count() <= 256
        && text
            .chars()
            .all(|c| !c.is_control() && !is_cf(c) && !matches!(c, '"' | '\\'));
    if plain { text.to_owned() } else { quote(text) }
}

pub(super) fn short_id(id: &str) -> String {
    if id.chars().count() > 8 {
        format!("{}-…", id.chars().take(8).collect::<String>())
    } else {
        id.to_owned()
    }
}

/// `"<display name>" (daemon <short id>)`.
pub(crate) fn describe_runtime(runtime: &LiveRuntime) -> String {
    format!(
        "{} (daemon {})",
        quote(&runtime.display_name),
        safe(&short_id(&runtime.daemon_id))
    )
}

/// `YYYY-MM-DD` (UTC) of a Unix time in milliseconds.
pub(crate) fn date_of(at: Timestamp) -> String {
    let days = at.0.div_euclid(86_400_000);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

/// Hash of the plan's canonical form: the scope and, for every change in order, its action, kind,
/// subject, remote ID and full desired values. `DefaultHasher::new()` has fixed keys, so the value
/// is stable for one Fogón build.
pub(crate) fn fingerprint(destination: &str, workspace: &str, changes: &[PlannedChange]) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    let mut put = |text: &str| {
        hasher.write(&(text.len() as u64).to_le_bytes());
        hasher.write(text.as_bytes());
    };
    put(destination);
    put(workspace);
    for change in changes {
        put(&format!("{:?}", change.action));
        put(change.kind.id());
        put(&change.subject);
        put(change.remote_id.as_ref().map_or("", RemoteId::as_str));
        put(&format!("{:?}", change.data));
    }
    format!("{:016x}", hasher.finish())
}
