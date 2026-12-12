//! What the daemon does with the orchestrator: it reads the work (tickets and runs) through the
//! control port, keeps the last read for the board, the activity and the stats, follows the
//! orchestrator's event stream (D130) instead of polling it, and turns what changed into the
//! daemon's own events (FOGO-85 "3. Service (board)", "Event stream").

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fogon_core::chat::control::{ControlApi, ControlEvent};
use fogon_core::factory::application::{
    ApplyReport, Clock, DeclarativeTarget, DoctorInputs, DoctorReport, OrchestratorAccess,
    OrchestratorProbe, PlaneTarget, RuntimeFact, SandboxAccess, SkillPack, SyncContext, SyncError,
    SyncPlan, apply_sync, desired_projects, plan_sync, run_doctor,
};
use fogon_core::factory::domain::{Factory, StateScope, Timestamp};
use fogon_core::metrics::application::{
    ActivityContext, ActivityFilter, ActivityRun, BoardContext, MetricsError, StatsDocument,
    activity_over, board_over, snapshot_over, usage_report_for,
};
use fogon_core::metrics::domain::{
    Board, Burner, CostRules, EventPayload, IssueRef, KitchenState, PassItem, RailItem, RunView,
    Snapshot, diff,
};
use fogon_core::shared::domain::{Name, format_rfc3339, quote};
use fogon_core::work::application::{CreateTicket, DomainEvent, WorkError};
use fogon_core::work::domain::{DEFAULT_WORKSPACE, Origin, TicketStatus, WorkspaceName};
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};

use crate::agents::{AgentDesk, LocalDesk, RemoteDesk};
use crate::approvals::{AgentsSetup, Approvals, Live};
use crate::chat::Chat;
use crate::conversations::{ConversationDesk, LocalConversations, RemoteConversations};
use crate::events::EventLog;
use crate::pass::{ActionFailure, MergeRequest, PassFailure, PassHub, PassSetup, Round, Tuning};
use crate::problems::Problems;
use crate::swap::Swap;
use crate::tickets::{RunRefusals, TicketPrs};
use crate::view::{ProjectsView, pass_setup_of};
use crate::work::{Roster, SCOPE, WorkMetrics, WorkView, board_status};
use crate::workspace_tickets::{
    LocalWorkspaceTickets, RemoteWorkspaceTickets, WorkspaceTicketDesk,
};

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;
/// How long a read of the work answers the requests that follow it.
const FRESH: Duration = Duration::from_secs(2);
/// Events that come close together are one read.
const SETTLE: Duration = Duration::from_millis(150);
/// How long the stream waits before it reconnects, at first and at most.
const RECONNECT: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);
/// A run that ended is watched this long more (its last refusals and problems).
const WATCH_AFTER_END: i64 = 2 * 60 * 1000;
/// How often the problem table is read for reports that did not come as run events.
const PROBLEMS_EVERY: Duration = Duration::from_secs(5);
/// The stored answers of `fireTicket` writes kept.
const FIRED_MAX: usize = 256;

/// The system clock.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        Timestamp(i64::try_from(millis).unwrap_or(i64::MAX))
    }
}

/// Why the board could not be answered.
pub(crate) enum ServiceError {
    /// The `project` is not one of the factory's.
    UnknownProject,
    /// The orchestrator or the state could not be read. The detail is not served.
    State,
}

/// Why a ticket could not be fired.
pub(crate) enum FireFailure {
    /// The project is not one of the factory's.
    UnknownProject,
    /// The project is not on the orchestrator yet.
    NotAllowed,
    /// The `Idempotency-Key` was used with another request.
    Conflict,
    /// The orchestrator could not be reached.
    Unavailable,
}

/// What the last reads of the orchestrator did.
#[derive(Default)]
struct Status {
    last_success_at: Option<Timestamp>,
    last_error: Option<String>,
    /// The reads since the last success have failed (`collector.failed` was sent).
    failing: bool,
    /// What the last successful read saw; the next one is diffed against it.
    snapshot: Option<Snapshot>,
}

/// How the daemon reaches the orchestrator for the doctor and says where it is, for the sync's
/// header: `this machine` in local mode, the URL in remote mode.
pub(crate) struct Reach {
    /// Where the sync applies.
    pub(crate) destination: String,
    /// What the doctor checks: the daemon itself (local) or a probe of the remote orchestrator.
    pub(crate) doctor: DoctorSource,
    /// Where the workspaces are listed from (D140).
    pub(crate) workspaces: Arc<dyn WorkspaceList>,
}

/// The names of the workspaces of the orchestrator.
#[async_trait::async_trait]
pub(crate) trait WorkspaceList: Send + Sync {
    async fn names(&self) -> Result<Vec<String>, WorkError>;

    /// The `default` workspace as the target of a sync (D139): the control plane in this process
    /// or the remote orchestrator, through the same planning and apply code.
    fn sync_target(&self) -> Box<dyn DeclarativeTarget + '_>;

    /// The agents of one workspace (S1, D140), for the desktop.
    fn desk(&self, workspace: &WorkspaceName) -> Box<dyn AgentDesk>;

    /// The conversations of one workspace (S9, D145), for the desktop.
    fn conversations(&self, workspace: &WorkspaceName) -> Box<dyn ConversationDesk>;

    /// The workspace tickets of one workspace (S5, D142), for the desktop.
    fn workspace_tickets(&self, workspace: &WorkspaceName) -> Box<dyn WorkspaceTicketDesk>;

    /// The secrets of one workspace (S6, D143), for the desktop: a client of the orchestrator
    /// that encrypts to its runtimes' keys. `None` in local mode, which has no runtime keys.
    fn secrets(&self, workspace: &WorkspaceName) -> Option<fogon_orchestrator_client::UserClient>;
}

/// Local mode: the control plane inside this process.
pub(crate) struct LocalWorkspaces(
    pub(crate) fogon_core::work::application::ControlPlane,
    /// The agents' memory proposals, when this machine has the memory (D146).
    pub(crate) Option<Arc<dyn fogon_brasa::MemoryReview>>,
);

#[async_trait::async_trait]
impl WorkspaceList for LocalWorkspaces {
    async fn names(&self) -> Result<Vec<String>, WorkError> {
        let found = self.0.workspaces().await?;
        Ok(found
            .into_iter()
            .map(|workspace| workspace.name.to_string())
            .collect())
    }

    fn sync_target(&self) -> Box<dyn DeclarativeTarget + '_> {
        Box::new(PlaneTarget::new(self.0.clone(), WorkspaceName::default()))
    }

    fn desk(&self, workspace: &WorkspaceName) -> Box<dyn AgentDesk> {
        Box::new(LocalDesk::new(
            self.0.clone(),
            workspace.clone(),
            self.1.clone(),
        ))
    }

    fn conversations(&self, workspace: &WorkspaceName) -> Box<dyn ConversationDesk> {
        Box::new(LocalConversations::new(self.0.clone(), workspace.clone()))
    }

    fn workspace_tickets(&self, workspace: &WorkspaceName) -> Box<dyn WorkspaceTicketDesk> {
        Box::new(LocalWorkspaceTickets::new(
            self.0.clone(),
            workspace.clone(),
        ))
    }

    fn secrets(&self, _workspace: &WorkspaceName) -> Option<fogon_orchestrator_client::UserClient> {
        None
    }
}

/// Remote mode: the workspaces the user's token can see.
pub(crate) struct RemoteWorkspaces(pub(crate) fogon_orchestrator_client::UserClient);

#[async_trait::async_trait]
impl WorkspaceList for RemoteWorkspaces {
    async fn names(&self) -> Result<Vec<String>, WorkError> {
        let found = self.0.workspaces().await?;
        Ok(found.into_iter().map(|workspace| workspace.name).collect())
    }

    fn sync_target(&self) -> Box<dyn DeclarativeTarget + '_> {
        Box::new(&self.0)
    }

    fn desk(&self, workspace: &WorkspaceName) -> Box<dyn AgentDesk> {
        Box::new(RemoteDesk(self.0.in_workspace(workspace.clone())))
    }

    fn conversations(&self, workspace: &WorkspaceName) -> Box<dyn ConversationDesk> {
        Box::new(RemoteConversations(self.0.in_workspace(workspace.clone())))
    }

    fn workspace_tickets(&self, workspace: &WorkspaceName) -> Box<dyn WorkspaceTicketDesk> {
        Box::new(RemoteWorkspaceTickets(
            self.0.in_workspace(workspace.clone()),
        ))
    }

    fn secrets(&self, workspace: &WorkspaceName) -> Option<fogon_orchestrator_client::UserClient> {
        Some(self.0.in_workspace(workspace.clone()))
    }
}

/// What the doctor asks about the orchestrator.
pub(crate) enum DoctorSource {
    /// Local mode: the orchestrator lives inside `fogond`.
    Local,
    /// Remote mode: connect and check.
    Remote(Arc<dyn OrchestratorProbe>),
}

/// The doctor's view of a remote orchestrator: its version and its runtimes.
pub(crate) struct RemoteProbe {
    pub(crate) base: String,
    pub(crate) client: fogon_orchestrator_client::UserClient,
}

#[async_trait::async_trait]
impl OrchestratorProbe for RemoteProbe {
    async fn version(&self) -> Result<String, String> {
        // The version route needs no token: the runtimes read below proves the token.
        let version = fogon_orchestrator_client::server_version(&self.base)
            .await
            .map_err(|_| "the orchestrator could not be reached".to_owned())?;
        Ok(version["version"].as_str().unwrap_or("unknown").to_owned())
    }

    async fn runtimes(&self) -> Result<Vec<RuntimeFact>, String> {
        let runtimes =
            self.client.runtimes().await.map_err(|_| {
                "the runtimes could not be read: is the user token valid?".to_owned()
            })?;
        Ok(runtimes
            .into_iter()
            .map(|runtime| RuntimeFact {
                name: runtime.name,
                online: runtime.online,
                providers: runtime.providers,
            })
            .collect())
    }
}

/// How long a read of the orchestrator's projects serves the readers that poll.
const PROJECTS_FRESH: Duration = Duration::from_secs(2);
/// How long the readers that poll wait before asking an orchestrator that did not answer again.
const BACK_OFF: Duration = Duration::from_secs(5);

/// The control port, the state and what they need to answer the board.
pub(crate) struct Engine {
    control: Arc<dyn ControlApi>,
    store: SqliteStateStore,
    scope: StateScope,
    /// Prices and billing of the factory, built once at start.
    costing: CostRules,
    events: Arc<EventLog>,
    status: Mutex<Status>,
    /// The projects and agents of the factory as the board reads them.
    roster: Swap<Roster>,
    /// The projects the orchestrator holds, as every reader sees them (T2.4e).
    projects: Swap<ProjectsView>,
    /// Projects a file stopped listing that the orchestrator still holds until the next sync
    /// archives them: the readers do not see them.
    withdrawn: Mutex<HashSet<String>>,
    /// One read of the orchestrator's projects at a time, so an older read never replaces a newer.
    reading: tokio::sync::Mutex<()>,
    /// When the projects were last read from the orchestrator, and whether it answered.
    last_read: Mutex<Option<(Instant, bool)>>,
    /// The last read of the work and when it was taken.
    view: tokio::sync::Mutex<Option<(Instant, Arc<WorkView>)>>,
    /// Something happened since the last read.
    dirty: AtomicBool,
    chat: Arc<Chat>,
    /// The pass: linked pull requests and GitHub facts.
    pass: PassHub,
    /// The factory and where `factory.yaml` is.
    source: FactorySource,
    /// The approval cards: detection from the run events and the decisions. `None` when the
    /// factory's file is not known.
    approvals: Option<Approvals>,
    /// The problems the agents report (D103).
    problems: Problems,
    /// Where the sync applies and what the doctor checks.
    reach: Reach,
    fired: Mutex<VecDeque<Fired>>,
}

/// A fired ticket's answer, by (project, `Idempotency-Key`), with the request it answered.
type Fired = ((String, String), (String, Value));

/// The factory and where its file is.
pub(crate) struct FactorySource {
    /// Replaced when a project is added or removed.
    pub(crate) factory: Swap<Factory>,
    /// Where `factory.yaml` is (the approval cards change it) and the agents' machine.
    pub(crate) file: Option<(std::path::PathBuf, AgentsSetup)>,
}

/// What the engine is built from besides the control port and the state: the costing, the chat
/// roster, the pass setup and the factory.
pub(crate) type EngineParts = (
    CostRules,
    Vec<(String, Option<String>)>,
    PassSetup,
    FactorySource,
);

impl Engine {
    pub(crate) fn new(
        control: Arc<dyn ControlApi>,
        store: SqliteStateStore,
        reach: Reach,
        (costing, chat_roster, setup, source): EngineParts,
        events: Arc<EventLog>,
    ) -> Self {
        let scope = StateScope::new(SCOPE).unwrap_or_else(|_| unreachable_scope());
        let tickets = Arc::new(TicketPrs::new(control.clone()));
        let pass = PassHub::new((tickets, events.clone()), setup, Tuning::from_env());
        let seed = ProjectsView::of_factory(&source.factory.get());
        let approvals = source.file.as_ref().map(|(path, agents)| {
            Approvals::new(
                (
                    store.clone(),
                    Arc::new(RunRefusals::new(control.clone())),
                    scope.clone(),
                    events.clone(),
                ),
                (&source.factory.get(), &seed),
                path.clone(),
                agents,
            )
        });
        let problems = Problems::new(store.clone(), control.clone(), events.clone());
        let chat = Arc::new(Chat::new(control.clone(), events.clone(), chat_roster));
        let roster = Swap::new(Arc::new(Roster::of(&seed)));
        Self {
            control,
            store,
            scope,
            costing,
            events,
            status: Mutex::new(Status::default()),
            roster,
            projects: Swap::new(Arc::new(seed)),
            withdrawn: Mutex::new(HashSet::new()),
            reading: tokio::sync::Mutex::new(()),
            last_read: Mutex::new(None),
            view: tokio::sync::Mutex::new(None),
            dirty: AtomicBool::new(true),
            chat,
            pass,
            source,
            approvals,
            problems,
            reach,
            fired: Mutex::new(VecDeque::new()),
        }
    }

    /// The chat with the project's agent.
    pub(crate) fn chat(&self) -> &Arc<Chat> {
        &self.chat
    }

    /// Puts a reloaded factory in front of everything the engine read from it. The projects reach
    /// the orchestrator, and the readers see what it holds once it has them.
    pub(crate) fn reload(self: &Arc<Self>, factory: &Arc<Factory>) {
        let before = self.source.factory.get();
        {
            let mut withdrawn = self
                .withdrawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let now: HashSet<&str> = factory.projects().iter().map(|p| p.name.as_str()).collect();
            withdrawn.retain(|name| !now.contains(name.as_str()));
            withdrawn.extend(
                before
                    .projects()
                    .iter()
                    .map(|project| project.name.as_str())
                    .filter(|name| !now.contains(name))
                    .map(str::to_owned),
            );
        }
        self.source.factory.set(factory.clone());
        self.dirty.store(true, Ordering::SeqCst);
        // What the files list is in front of the readers now; the orchestrator's answer follows.
        let seen = self.projects.get();
        let mut view = ProjectsView::of_factory(factory);
        view.projects.extend(
            seen.projects
                .iter()
                .filter(|p| {
                    !self.is_withdrawn(p.name.as_str())
                        && !factory.projects().iter().any(|f| f.name == p.name)
                })
                .cloned(),
        );
        self.show(factory, view);
        let engine = self.clone();
        tokio::spawn(async move {
            let factory = engine.source.factory.get();
            apply_projects(engine.control.as_ref(), &factory).await;
            engine.refresh_projects().await;
        });
    }

    fn is_withdrawn(&self, name: &str) -> bool {
        self.withdrawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(name)
    }

    /// Puts `view` in front of every part that read the projects.
    fn show(&self, factory: &Factory, view: ProjectsView) {
        if *self.projects.get() == view {
            return;
        }
        self.chat.reload(view.chat_roster());
        self.pass.reload(&pass_setup_of(&view));
        self.roster.set(Arc::new(Roster::of(&view)));
        if let Some(approvals) = &self.approvals {
            approvals.retarget(factory, &view);
        }
        self.projects.set(Arc::new(view));
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// The projects as the readers see them, read from the orchestrator now. When it cannot be
    /// reached the last view stays.
    pub(crate) async fn refresh_projects(&self) -> Arc<ProjectsView> {
        let _one_read = self.reading.lock().await;
        let held = self.control.projects().await;
        *self
            .last_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), held.is_ok()));
        // The readers keep the last view; those that poll back off (`recent_projects`).
        let Ok(held) = held else {
            return self.projects.get();
        };
        {
            // A withdrawn project the orchestrator no longer holds is gone for good.
            let mut withdrawn = self
                .withdrawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            withdrawn.retain(|name| held.iter().any(|project| &project.name == name));
        }
        let factory = self.source.factory.get();
        let held: Vec<_> = held
            .into_iter()
            .filter(|project| !self.is_withdrawn(&project.name))
            .collect();
        self.show(&factory, ProjectsView::of_orchestrator(&held, &factory));
        self.projects.get()
    }

    /// The projects for a reader that polls (the kitchen, the chat, the approvals, the list): the
    /// last view when the orchestrator was read under [`PROJECTS_FRESH`] ago, or failed under [`BACK_OFF`]
    /// ago, so that polls do not queue round trips on a slow or unreachable orchestrator; else a
    /// read now. Writes call [`Self::refresh_projects`], which always reads.
    pub(crate) async fn recent_projects(&self) -> Arc<ProjectsView> {
        let last = *self
            .last_read
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((at, answered)) = last
            && at.elapsed() < if answered { PROJECTS_FRESH } else { BACK_OFF }
        {
            return self.projects.get();
        }
        self.refresh_projects().await
    }

    /// Puts the factory's projects on the orchestrator now (what a reload does in the background).
    pub(crate) async fn apply_factory(&self) {
        apply_projects(self.control.as_ref(), &self.source.factory.get()).await;
        self.refresh_projects().await;
    }

    /// The projects the orchestrator knows, each with its workspace.
    pub(crate) async fn synced(&self) -> Result<HashMap<String, String>, ServiceError> {
        let projects = self
            .control
            .projects()
            .await
            .map_err(|_| ServiceError::State)?;
        Ok(projects
            .into_iter()
            .map(|project| (project.name, project.workspace.to_string()))
            .collect())
    }

    /// The workspaces of the orchestrator: `default` first, then the others by name. `default`
    /// is always there, as the paths without a workspace mean it.
    pub(crate) async fn workspaces(&self) -> Result<Vec<String>, ServiceError> {
        let mut names = self
            .reach
            .workspaces
            .names()
            .await
            .map_err(|_| ServiceError::State)?;
        names.retain(|name| name != DEFAULT_WORKSPACE);
        names.sort();
        names.dedup();
        names.insert(0, DEFAULT_WORKSPACE.to_owned());
        Ok(names)
    }

    /// The agents of `workspace` (S1, D140).
    pub(crate) fn agent_desk(&self, workspace: &WorkspaceName) -> Box<dyn AgentDesk> {
        self.reach.workspaces.desk(workspace)
    }

    /// The conversations of `workspace` (S9, D145).
    pub(crate) fn conversation_desk(&self, workspace: &WorkspaceName) -> Box<dyn ConversationDesk> {
        self.reach.workspaces.conversations(workspace)
    }

    /// The workspace tickets of `workspace` (S5, D142).
    pub(crate) fn workspace_ticket_desk(
        &self,
        workspace: &WorkspaceName,
    ) -> Box<dyn WorkspaceTicketDesk> {
        self.reach.workspaces.workspace_tickets(workspace)
    }

    /// The secrets client of `workspace`, when the orchestrator is remote (S6, D143).
    pub(crate) fn secrets(
        &self,
        workspace: &WorkspaceName,
    ) -> Option<fogon_orchestrator_client::UserClient> {
        self.reach.workspaces.secrets(workspace)
    }

    /// What `fogon sync` would change in the orchestrator for `factory` (D95). Reads only.
    pub(crate) async fn sync_plan(&self, factory: &Factory) -> Result<SyncPlan, SyncError> {
        let target = self.reach.workspaces.sync_target();
        plan_sync(&self.sync_context(factory, &*target)).await
    }

    /// Applies the plan whose fingerprint is `expected`, the way `fogon sync --apply` does.
    pub(crate) async fn sync_apply(
        &self,
        factory: &Factory,
        expected: &str,
    ) -> Result<ApplyReport, SyncError> {
        let target = self.reach.workspaces.sync_target();
        apply_sync(&self.sync_context(factory, &*target), expected).await
    }

    fn sync_context<'a>(
        &'a self,
        factory: &'a Factory,
        target: &'a dyn DeclarativeTarget,
    ) -> SyncContext<'a> {
        SyncContext {
            factory,
            target,
            destination: &self.reach.destination,
            skills: &fogon_yaml::EmbeddedSkillPack,
        }
    }

    /// The problems the agents report.
    pub(crate) fn problems(&self) -> &Problems {
        &self.problems
    }

    /// The approval cards.
    pub(crate) fn approvals(&self) -> Option<&Approvals> {
        self.approvals.as_ref()
    }

    /// The daemon's clock.
    pub(crate) fn now() -> Timestamp {
        SystemClock.now()
    }

    /// The doctor: the orchestrator (inside this process, or the remote one), its runtime and the
    /// sandboxes. Reads only.
    pub(crate) async fn doctor(
        &self,
        factory: &Factory,
        home: Option<&std::path::Path>,
    ) -> DoctorReport {
        let orchestrator = match &self.reach.doctor {
            DoctorSource::Local => OrchestratorAccess::Local("inside fogond"),
            DoctorSource::Remote(probe) => OrchestratorAccess::Connect(probe.as_ref()),
        };
        // The same facts `fogon doctor` gathers (one implementation, in the launcher crate).
        let (facts, skip): (
            Option<fogon_core::factory::application::SandboxFacts>,
            Option<String>,
        ) = if fogon_core::factory::application::uses_sandboxes(factory) {
            match sandbox_facts(home).await {
                Ok(facts) => (Some(facts), None),
                Err(reason) => (None, Some(reason)),
            }
        } else {
            (None, Some("the host launcher has no sandbox".to_owned()))
        };
        let sandboxes = match (&skip, &facts) {
            (Some(reason), _) => SandboxAccess::Skip(reason),
            (None, Some(facts)) => SandboxAccess::Facts(facts),
            (None, None) => SandboxAccess::Skip("sandboxes were not looked at"),
        };
        run_doctor(
            factory,
            &DoctorInputs {
                orchestrator,
                sandboxes,
                host: None,
            },
        )
        .await
    }

    /// `last_success_at` and `last_error` of `GET /v1/health`: the last read of the orchestrator.
    pub(crate) fn collector(&self) -> Value {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        json!({
            "last_success_at": status.last_success_at.map(rfc3339),
            "last_error": status.last_error,
        })
    }

    // ---- reading the work

    /// The work as last read; a read is taken when the last one is old or something happened.
    async fn view(&self) -> Result<Arc<WorkView>, WorkError> {
        let mut slot = self.view.lock().await;
        if let Some((at, view)) = slot.as_ref()
            && at.elapsed() < FRESH
            && !self.dirty.load(Ordering::SeqCst)
        {
            return Ok(view.clone());
        }
        self.dirty.store(false, Ordering::SeqCst);
        match WorkView::read(self.control.as_ref()).await {
            Ok(view) => {
                let view = Arc::new(view);
                *slot = Some((Instant::now(), view.clone()));
                Ok(view)
            }
            Err(error) => {
                self.dirty.store(true, Ordering::SeqCst);
                Err(error)
            }
        }
    }

    async fn metrics(&self) -> Result<WorkMetrics, ServiceError> {
        self.recent_projects().await;
        let view = self.view().await.map_err(|_| ServiceError::State)?;
        Ok(WorkMetrics {
            view,
            roster: (*self.roster.get()).clone(),
        })
    }

    async fn board_context<'a>(&'a self, metrics: &'a WorkMetrics) -> BoardContext<'a> {
        let now = SystemClock.now();
        BoardContext {
            state: &self.store,
            store: metrics,
            scope: &self.scope,
            now,
            day: local_day(now).await,
        }
    }

    async fn snapshot(&self) -> Result<Snapshot, ServiceError> {
        let metrics = self.metrics().await?;
        let ctx = self.board_context(&metrics).await;
        snapshot_over(&metrics.roster.projects, &metrics.roster.agents, &ctx)
            .await
            .map_err(|_| ServiceError::State)
    }

    // ---- following the orchestrator

    /// Follows the orchestrator's events until the task is dropped: every burst of events is one
    /// read, and what changed becomes the daemon's events. A broken stream reconnects (resuming
    /// from the last id when the orchestrator keeps one) with a growing wait.
    pub(crate) async fn follow(self: Arc<Self>) {
        let mut last: Option<String> = None;
        let mut wait = RECONNECT;
        loop {
            let factory = self.source.factory.get();
            apply_projects(self.control.as_ref(), &factory).await;
            self.refresh_projects().await;
            match self.control.events(last.as_deref()).await {
                Ok(mut stream) => {
                    self.refresh().await;
                    wait = RECONNECT;
                    loop {
                        let first = match stream.next().await {
                            Ok(Some(event)) => event,
                            Ok(None) => return,
                            Err(_) => break,
                        };
                        let mut batch = vec![first];
                        while let Ok(Ok(Some(more))) =
                            tokio::time::timeout(SETTLE, stream.next()).await
                        {
                            batch.push(more);
                        }
                        for event in batch {
                            match event {
                                ControlEvent::Domain { id, event } => {
                                    if id.is_some() {
                                        last = id;
                                    }
                                    self.chat.on_domain(&event).await;
                                    self.touch(&event);
                                }
                                ControlEvent::Resync => {
                                    self.dirty.store(true, Ordering::SeqCst);
                                }
                            }
                        }
                        self.refresh().await;
                    }
                    self.fail("the orchestrator's event stream broke");
                }
                Err(error) => self.fail(&quote(&error.to_string())),
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RECONNECT_MAX);
        }
    }

    /// Announces the problems that reached the state database from outside (the agent's own tool
    /// writes there), every few seconds, until the task is dropped.
    pub(crate) async fn watch_problems(self: Arc<Self>) {
        loop {
            tokio::time::sleep(PROBLEMS_EVERY).await;
            self.problems.scan().await;
        }
    }

    fn touch(&self, _event: &DomainEvent) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    fn fail(&self, message: &str) {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if !std::mem::replace(&mut status.failing, true) {
            self.events
                .append("collector.failed", &json!({"message": message}));
        }
        status.last_error = Some(message.to_owned());
    }

    /// One read of the work now, and what follows from it.
    ///
    /// The events: the first failure of a streak is `collector.failed`; the success that ends it,
    /// `collector.recovered`; every success after the first appends the diff of the snapshot
    /// against the last one (the first only sets the baseline).
    pub(crate) async fn refresh(&self) {
        self.dirty.store(true, Ordering::SeqCst);
        let view = match self.view().await {
            Ok(view) => view,
            Err(error) => {
                self.fail(&quote(&error.to_string()));
                return;
            }
        };
        let Ok(next) = self.snapshot().await else {
            self.fail("the work could not be read");
            return;
        };
        let (baseline, done) = {
            let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            status.last_success_at = Some(SystemClock.now());
            status.last_error = None;
            if std::mem::take(&mut status.failing) {
                self.events.append("collector.recovered", &json!({}));
            }
            let previous = status.snapshot.replace(next.clone());
            let baseline = previous.is_none();
            let mut done = Vec::new();
            if let Some(previous) = previous {
                for payload in diff(&previous, &next) {
                    if let Some(issue) = reached_the_pass(&payload) {
                        self.chat.notice(issue, SystemClock.now());
                    }
                    if let EventPayload::IssueStatusChanged { issue, .. } = &payload
                        && issue.status == "done"
                    {
                        done.push(issue.clone());
                    }
                    let (kind, data) = payload_json(&payload);
                    self.events.append(kind, &data);
                }
            }
            (baseline, done)
        };
        let chats: Vec<_> = view
            .tickets
            .iter()
            .filter(|ticket| ticket.origin == Origin::Chat)
            .map(|ticket| (ticket.clone(), view.runs_of(ticket).to_vec()))
            .collect();
        self.chat.reconcile(&chats).await;
        self.watch_runs(&view, baseline).await;
        if !baseline {
            self.track_pass(&next, done).await;
        }
    }

    /// The runs worth reading for refusals and problems: those in flight and those that just
    /// ended.
    async fn watch_runs(&self, view: &WorkView, baseline: bool) {
        let now = SystemClock.now().0;
        let mut live: Vec<Live> = Vec::new();
        let mut reports: Vec<(String, String, bool)> = Vec::new();
        for ticket in &view.tickets {
            for run in view.runs_of(ticket) {
                let ended = run.finished_at.is_some_and(|at| now - at > WATCH_AFTER_END);
                if ended {
                    continue;
                }
                let in_flight = !run.status.is_final();
                reports.push((ticket.project.clone(), run.id.to_string(), in_flight));
                live.push(Live {
                    run: run.id.to_string(),
                    issue_key: ticket.key.to_string(),
                    agent: ticket.project.clone(),
                    // Until the grace passes a finished run is read as one more time.
                    in_flight: true,
                });
            }
        }
        self.problems.ingest(&reports).await;
        if let Some(approvals) = &self.approvals {
            let (day_start, _) = local_day(SystemClock.now()).await;
            approvals.scan(&live, (baseline, now, day_start.0)).await;
        }
    }

    /// The pass's part of a read that is not the baseline: refreshes the pull requests of the
    /// first 20 issues at the pass (oldest first) and ships the issues that reached `done`.
    async fn track_pass(&self, snapshot: &Snapshot, done: Vec<IssueRef>) {
        let pass_keys = self.board(None).await.map_or_else(
            |_| Vec::new(),
            |board| board.pass.into_iter().map(|item| item.issue.key).collect(),
        );
        self.pass
            .cycle(&Round {
                snapshot,
                pass_keys,
                done,
            })
            .await;
    }

    async fn board(&self, project: Option<&Name>) -> Result<Board, MetricsError> {
        let metrics = self
            .metrics()
            .await
            .map_err(|_| MetricsError::UnknownProject)?;
        let ctx = self.board_context(&metrics).await;
        board_over(
            &metrics.roster.projects,
            &metrics.roster.agents,
            &ctx,
            project,
        )
        .await
    }

    // ---- what the routes answer

    /// The body of `GET /v1/issues/{key}/pass`.
    pub(crate) async fn pass(&self, key: &str) -> Result<Value, PassFailure> {
        let snapshot = self.snapshot().await.map_err(|_| PassFailure::State)?;
        self.pass.pass(&snapshot, key).await
    }

    /// The body of `GET /v1/issues/{key}/check`.
    pub(crate) async fn check(&self, key: &str) -> Result<Value, PassFailure> {
        let snapshot = self.snapshot().await.map_err(|_| PassFailure::State)?;
        self.pass.check(&snapshot, key).await
    }

    /// `POST /v1/issues/{key}/merge`.
    pub(crate) async fn merge(
        &self,
        key: &str,
        request: MergeRequest,
        idempotency: Option<&str>,
    ) -> Result<(u16, Value), ActionFailure> {
        let snapshot = self.snapshot().await.map_err(|_| ActionFailure::State)?;
        self.pass.merge(&snapshot, key, request, idempotency).await
    }

    /// `POST /v1/projects/{project}/tickets`: a ticket sent to the project's agent. The same
    /// `Idempotency-Key` with the same ticket answers what the first call answered.
    pub(crate) async fn fire(
        &self,
        project: &str,
        title: &str,
        description: &str,
        idempotency: Option<&str>,
    ) -> Result<Value, FireFailure> {
        if !self
            .roster
            .get()
            .projects
            .iter()
            .any(|known| known.name.as_str() == project)
        {
            return Err(FireFailure::UnknownProject);
        }
        let payload = format!("{title}\u{0}{description}");
        if let Some(key) = idempotency {
            let fired = self.fired.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, (stored, body))) =
                fired.iter().find(|((p, k), _)| p == project && k == key)
            {
                return if *stored == payload {
                    Ok(body.clone())
                } else {
                    Err(FireFailure::Conflict)
                };
            }
        }
        let posted = self
            .control
            .create_ticket(CreateTicket {
                project: project.to_owned(),
                title: title.to_owned(),
                description: description.to_owned(),
                origin: Origin::Api,
                send_to_work: true,
            })
            .await
            .map_err(|error| match error {
                WorkError::NotFound { .. } => FireFailure::NotAllowed,
                _ => FireFailure::Unavailable,
            })?;
        let ticket = posted.ticket;
        let body =
            json!({"issue": ticket.key.to_string(), "status": board_status(TicketStatus::Todo)});
        let reference = json!({
            "key": ticket.key.to_string(),
            "title": ticket.title,
            "project": ticket.project,
            "status": board_status(ticket.status),
        });
        self.events
            .append("ticket.fired", &json!({"issue": reference}));
        if let Some(key) = idempotency {
            let mut fired = self.fired.lock().unwrap_or_else(PoisonError::into_inner);
            fired.push_back((
                (project.to_owned(), key.to_owned()),
                (payload, body.clone()),
            ));
            while fired.len() > FIRED_MAX {
                fired.pop_front();
            }
        }
        self.dirty.store(true, Ordering::SeqCst);
        Ok(body)
    }

    /// The body of `GET /v1/kitchen/state`.
    pub(crate) async fn kitchen_state(&self) -> Result<Value, ServiceError> {
        let board = self.board(None).await.map_err(|_| ServiceError::State)?;
        Ok(kitchen_json(&KitchenState::from_board(&board)))
    }

    /// The body of `GET /v1/activity`: one page of runs.
    pub(crate) async fn activity(&self, filter: &ActivityFilter) -> Result<Value, ServiceError> {
        let metrics = self.metrics().await?;
        let ctx = ActivityContext {
            state: &self.store,
            store: &metrics,
            scope: &self.scope,
            now: SystemClock.now(),
        };
        let page = activity_over(
            &metrics.roster.projects,
            &metrics.roster.agents,
            &ctx,
            filter,
        )
        .await
        .map_err(|_| ServiceError::State)?;
        Ok(json!({
            "runs": page.runs.iter().map(activity_json).collect::<Vec<_>>(),
            "next_cursor": page.next_cursor.map(|cursor| cursor.to_string()),
        }))
    }

    /// The body of `GET /v1/stats` for `[since, until)`: the `fogon.stats/v2` document.
    pub(crate) async fn stats(
        &self,
        since: Timestamp,
        until: Timestamp,
        project: Option<&Name>,
    ) -> Result<StatsDocument, ServiceError> {
        let metrics = self.metrics().await?;
        let report = usage_report_for(
            &metrics,
            &self.scope,
            (since, until),
            &self.costing,
            project.map(Name::as_str),
        )
        .await
        .map_err(|_| ServiceError::State)?;
        Ok(StatsDocument::new((since, until), &report))
    }

    /// The body of `GET /v1/service`.
    pub(crate) async fn service(&self, project: Option<&str>) -> Result<Value, ServiceError> {
        let project = project
            .map(|name| {
                name.parse::<Name>()
                    .map_err(|_| ServiceError::UnknownProject)
            })
            .transpose()?;
        let mut board = self
            .board(project.as_ref())
            .await
            .map_err(|error| match error {
                MetricsError::UnknownProject => ServiceError::UnknownProject,
                _ => ServiceError::State,
            })?;
        for item in &mut board.pass {
            item.pr_count = self.pass.pr_count(&item.issue.key);
        }
        let collected_at = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_success_at;
        Ok(board_json(&board, collected_at))
    }
}

/// The scope is a constant that is valid; this is only here so `new` cannot fail.
fn unreachable_scope() -> StateScope {
    StateScope::new("fogon-scope").unwrap_or_else(|_| std::process::abort())
}

/// Puts the factory's projects on the orchestrator (the same call every time: an applied project
/// that did not change stays as it is). A failure is the next reconnect's to retry.
pub(crate) async fn apply_projects(control: &dyn ControlApi, factory: &Factory) {
    // The same projects `fogon sync` plans: the key prefix and what is stored agree with it.
    let skills = fogon_yaml::EmbeddedSkillPack.skills().unwrap_or_default();
    let live = control.projects().await.unwrap_or_default();
    let mut blockers = Vec::new();
    for project in desired_projects(factory, &skills, &live, &mut blockers) {
        // A project the orchestrator refuses (a taken prefix) does not stop the others.
        let _ = control.apply_project(project).await;
    }
}

fn rfc3339(at: Timestamp) -> Option<String> {
    format_rfc3339(at.0)
}

/// The local day of this machine around `now`, as `[start, end)`. The offset comes from the
/// system's `/bin/date`, not one found through `PATH` (no time-zone crate); when it cannot be had the day is the UTC one.
async fn local_day(now: Timestamp) -> (Timestamp, Timestamp) {
    let output = tokio::process::Command::new("/bin/date")
        .arg("+%z")
        .output()
        .await
        .ok();
    let offset = output
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| parse_offset(text.trim()))
        .unwrap_or(0);
    day_around(now, offset)
}

/// `+0530` or `-0300` as milliseconds east of UTC.
fn parse_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 60 + minutes) * 60_000)
}

/// The day containing `now` in a zone `offset` milliseconds east of UTC.
fn day_around(now: Timestamp, offset: i64) -> (Timestamp, Timestamp) {
    let start = (now.0 + offset).div_euclid(DAY_MILLIS) * DAY_MILLIS - offset;
    (Timestamp(start), Timestamp(start + DAY_MILLIS))
}

fn issue_json(issue: &IssueRef) -> Value {
    json!({
        "key": issue.key,
        "title": issue.title,
        "project": issue.project,
        "status": issue.status,
    })
}

fn merged(issue: &IssueRef, extra: Value) -> Value {
    let mut body = issue_json(issue);
    if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
        body.extend(extra);
    }
    body
}

fn rail_json(item: &RailItem) -> Value {
    merged(
        &item.issue,
        json!({"fired_at": item.fired_at.and_then(rfc3339), "repo": item.repo}),
    )
}

fn burner_json(burner: &Burner) -> Value {
    json!({
        "agent": burner.agent,
        "project": burner.project,
        "state": burner.state.id(),
        "issue": burner.issue.as_ref().map(issue_json),
        "on_burner_seconds": burner.on_burner_seconds,
    })
}

fn pass_json(item: &PassItem) -> Value {
    merged(
        &item.issue,
        json!({"pr_count": item.pr_count, "waiting_seconds": item.waiting_seconds}),
    )
}

/// The `KitchenState` schema of the contract.
fn kitchen_json(kitchen: &KitchenState) -> Value {
    json!({
        "agents_active": kitchen.agents_active,
        "waiting_at_pass": kitchen.waiting_at_pass,
        "task_blocked": kitchen.task_blocked,
        "stations": kitchen.stations.iter()
            .map(|(agent, state)| json!({"agent": agent, "state": state.id()}))
            .collect::<Vec<_>>(),
    })
}

/// The `Run` schema of the contract.
fn run_json(run: &RunView) -> Value {
    json!({
        "id": run.id,
        "agent": run.agent,
        "status": run.status,
        "in_flight": run.in_flight,
        "created_at": rfc3339(run.created_at),
        "started_at": run.started_at.and_then(rfc3339),
        "completed_at": run.completed_at.and_then(rfc3339),
        "tokens": {
            "input": run.tokens.input,
            "output": run.tokens.output,
            "cache_read": run.tokens.cache_read,
            "cache_write": run.tokens.cache_write,
            "total": run.tokens.total,
        },
    })
}

/// The `ActivityRun` schema of the contract: the `Run` fields beside the issue and the rest.
fn activity_json(entry: &ActivityRun) -> Value {
    let mut body = run_json(&entry.run);
    if let Some(body) = body.as_object_mut() {
        body.insert("issue".into(), issue_json(&entry.issue));
        body.insert("description".into(), json!(entry.description));
        body.insert("activity_status".into(), json!(entry.status.id()));
        body.insert("duration_seconds".into(), json!(entry.duration_seconds));
    }
    body
}

/// The `type` and the `data` of the event a payload becomes.
/// The issue of an event that put it on The Pass (`ready_for_human`).
fn reached_the_pass(payload: &EventPayload) -> Option<&IssueRef> {
    match payload {
        EventPayload::IssueAdded(issue) | EventPayload::IssueStatusChanged { issue, .. }
            if issue.status == "ready_for_human" =>
        {
            Some(issue)
        }
        _ => None,
    }
}

fn payload_json(payload: &EventPayload) -> (&'static str, Value) {
    match payload {
        EventPayload::IssueAdded(issue) => ("issue.added", json!({"issue": issue_json(issue)})),
        EventPayload::IssueStatusChanged { issue, from } => (
            "issue.status_changed",
            json!({"issue": issue_json(issue), "from": from, "to": issue.status}),
        ),
        EventPayload::RunStarted { issue, run } => (
            "run.started",
            json!({"issue": issue_json(issue), "run": run_json(run)}),
        ),
        EventPayload::RunFinished { issue, run } => (
            "run.finished",
            json!({"issue": issue_json(issue), "run": run_json(run)}),
        ),
        EventPayload::StationChanged { agent, from, to } => (
            "station.changed",
            json!({"agent": agent, "from": from.id(), "to": to.id()}),
        ),
        EventPayload::KitchenChanged(kitchen) => ("kitchen.changed", kitchen_json(kitchen)),
    }
}

/// The `Service` schema of the contract.
fn board_json(board: &Board, collected_at: Option<Timestamp>) -> Value {
    json!({
        "collected_at": collected_at.and_then(rfc3339),
        "rail": board.rail.iter().map(rail_json).collect::<Vec<_>>(),
        "burners": board.burners.iter().map(burner_json).collect::<Vec<_>>(),
        "pass": board.pass.iter().map(pass_json).collect::<Vec<_>>(),
        "today": {
            "served": board.today.served,
            "burned": board.today.burned,
        },
    })
}

/// What `sbx` says about the sandboxes, asked off the async threads.
async fn sandbox_facts(
    home: Option<&std::path::Path>,
) -> Result<fogon_core::factory::application::SandboxFacts, String> {
    let home = home.ok_or("HOME is not set")?.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let file = home.join(".fogon").join("sandbox.yaml");
        let settings = fogon_launcher::config::SandboxConfig::load(&file, &home)
            .map_err(|error| format!("sandbox.yaml: {error}"))?;
        fogon_launcher::sandbox_facts::sandbox_facts(&settings)
    })
    .await
    .map_err(|error| format!("the sandbox check did not finish: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_read_and_the_day_follows_the_zone() {
        assert_eq!(parse_offset("+0000"), Some(0));
        assert_eq!(parse_offset("-0300"), Some(-3 * 3_600_000));
        assert_eq!(parse_offset("+0530"), Some(19_800_000));
        for bad in ["", "0530", "+05", "+05:30", "+ab00", "é"] {
            assert_eq!(parse_offset(bad), None, "{bad:?}");
        }
        // 2026-12-07T02:00:00Z is still the 6th at UTC-3, and already the 7th at UTC+5:30.
        let now = Timestamp(1_796_608_800_000);
        assert_eq!(day_around(now, 0).0, Timestamp(1_796_601_600_000));
        let west = day_around(now, -3 * 3_600_000);
        assert_eq!(
            west.0,
            Timestamp(1_796_601_600_000 - 86_400_000 + 3 * 3_600_000)
        );
        assert_eq!(west.1.0 - west.0.0, DAY_MILLIS);
        assert!(west.0 <= now && now < west.1);
        let east = day_around(now, 19_800_000);
        assert!(east.0 <= now && now < east.1);
    }
}
