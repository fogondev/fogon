//! Local mode (D118, S5a): the orchestrator and one runtime in one process, joined in memory by
//! the same ports the remote mode uses. No second implementation: the control plane, the link,
//! the executor and the loop are the ones a deployed orchestrator and a remote runtime run.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::chat::control::{ControlApi, ControlEvent, ControlEvents};
use fogon_core::factory::application::PlaneTarget;
use fogon_core::work::application::{
    Clock, ControlPlane, CreateTicket, DomainEvent, EmptyPromptSource, EventBus, Ports,
    PostMessage, Posted, PromptSource, QueueWaker, TicketFilter, ToolHost, WorkError, WorkStore,
};
use fogon_core::work::domain::{
    Message, Project, Run, RunEvent, RunId, Ticket, TicketKey, TicketStatus, WorkspaceName,
};
use fogon_core::work::runtime::LocalLink;
use fogon_sqlite::SqliteWorkStore;
use tokio::sync::{Notify, broadcast};
use tokio::time::interval;

use crate::orchestrator::AgentWiring;
use crate::runtime::{RuntimeHandle, RuntimeParts, RuntimeSettings, start_runtime};
use crate::{SystemClock, UuidIds};

/// How often the local control plane looks for lapsed leases (10 s).
pub const SWEEP_EVERY: Duration = Duration::from_secs(10);

/// The long-poll's wait over tokio: a claiming runtime sleeps until work may exist, with a cap.
#[derive(Debug, Default)]
pub struct NotifyWaker(Notify);

#[async_trait]
impl QueueWaker for NotifyWaker {
    fn wake(&self) {
        self.0.notify_one();
    }

    async fn wait(&self, max_ms: u64) {
        let _ = tokio::time::timeout(Duration::from_millis(max_ms), self.0.notified()).await;
    }
}

/// How many events a reader may fall behind before it is told to read the state again.
const BUS_BACKLOG: usize = 256;

/// The event bus of the local node: what the use cases announce reaches every open stream.
#[derive(Debug, Clone)]
pub struct LocalBus(broadcast::Sender<DomainEvent>);

impl Default for LocalBus {
    fn default() -> Self {
        Self(broadcast::channel(BUS_BACKLOG).0)
    }
}

impl EventBus for LocalBus {
    fn publish(&self, event: DomainEvent) {
        // No reader open is not an error.
        let _ = self.0.send(event);
    }
}

/// The in-process adapter of [`ControlApi`] (D124): `fogond` and the control plane share a process.
#[derive(Clone)]
pub struct LocalControl {
    plane: ControlPlane,
    bus: LocalBus,
}

impl LocalControl {
    /// A control port over `plane`, whose bus is `bus`.
    #[must_use]
    pub fn new(plane: ControlPlane, bus: LocalBus) -> Self {
        Self { plane, bus }
    }

    /// The `default` workspace of this control plane as the target of `fogon sync` (D139).
    #[must_use]
    pub fn sync_target(&self) -> PlaneTarget {
        PlaneTarget::new(self.plane.clone(), WorkspaceName::default())
    }
}

struct LocalEvents(broadcast::Receiver<DomainEvent>);

#[async_trait]
impl ControlEvents for LocalEvents {
    async fn next(&mut self) -> Result<Option<ControlEvent>, WorkError> {
        match self.0.recv().await {
            Ok(event) => Ok(Some(ControlEvent::Domain { id: None, event })),
            Err(broadcast::error::RecvError::Lagged(_)) => Ok(Some(ControlEvent::Resync)),
            Err(broadcast::error::RecvError::Closed) => Ok(None),
        }
    }
}

#[async_trait]
impl ControlApi for LocalControl {
    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        self.plane.projects().await
    }

    async fn apply_project(&self, project: Project) -> Result<(), WorkError> {
        self.plane.apply_project(project).await
    }

    async fn create_ticket(&self, create: CreateTicket) -> Result<Posted, WorkError> {
        self.plane.create_ticket(create).await
    }

    async fn post_message(&self, post: PostMessage) -> Result<Posted, WorkError> {
        self.plane.post_message(post).await
    }

    async fn tickets(&self, filter: &TicketFilter, limit: u32) -> Result<Vec<Ticket>, WorkError> {
        self.plane.tickets(filter, limit).await
    }

    async fn ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        self.plane.ticket(key).await
    }

    async fn move_ticket(&self, key: &TicketKey, to: TicketStatus) -> Result<Ticket, WorkError> {
        self.plane.move_ticket(key, to).await
    }

    async fn cancel_ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        self.plane.cancel_ticket(key).await
    }

    async fn thread(
        &self,
        key: &TicketKey,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError> {
        self.plane.thread(key, after, limit).await
    }

    async fn runs(&self, key: &TicketKey) -> Result<Vec<Run>, WorkError> {
        self.plane.runs(key).await
    }

    async fn run_events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError> {
        self.plane.run_events(run, after, limit).await
    }

    async fn events(
        &self,
        _last_event_id: Option<&str>,
    ) -> Result<Box<dyn ControlEvents>, WorkError> {
        // In process nothing is lost between a read and the stream the caller opens next: it
        // reads the state after it subscribes.
        Ok(Box::new(LocalEvents(self.bus.0.subscribe())))
    }
}

/// The local node: the control plane and the runtime that works for it.
pub struct LocalNode {
    /// The use cases of the control plane (post a message, list tickets, cancel).
    pub control_plane: ControlPlane,
    /// The same plane through the port `fogond` uses, with its event stream.
    pub control: LocalControl,
    handle: RuntimeHandle,
}

impl LocalNode {
    /// Stops the runtime (and kills its agents) and the sweeper.
    pub async fn stop(self) {
        self.handle.stop().await;
    }
}

/// Builds the local node over the SQLite state database at `state_path` (created and migrated
/// when missing) and starts it.
///
/// # Errors
/// [`WorkError::Unavailable`] when the database cannot be opened.
pub async fn build_local(
    state_path: &Path,
    parts: RuntimeParts,
    settings: RuntimeSettings,
) -> Result<LocalNode, WorkError> {
    let store = SqliteWorkStore::open(state_path).await?;
    Ok(build_local_over(
        Arc::new(store),
        Arc::new(SystemClock),
        parts,
        settings,
    ))
}

/// Builds the local node as production runs it: the agents get the harness prompt stored with
/// their project and the work tools (and memory), as a deployed orchestrator serves them.
///
/// # Errors
/// [`WorkError::Unavailable`] when the database cannot be opened, or the memory database.
pub async fn build_local_wired(
    state_path: &Path,
    parts: RuntimeParts,
    settings: RuntimeSettings,
    wiring: &AgentWiring,
) -> Result<LocalNode, WorkError> {
    let store: Arc<dyn WorkStore> = Arc::new(SqliteWorkStore::open(state_path).await?);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let waker = Arc::new(NotifyWaker::default());
    let bus = LocalBus::default();
    let plane_ports = |prompts: Arc<dyn PromptSource>| Ports {
        store: store.clone(),
        clock: clock.clone(),
        ids: Arc::new(UuidIds),
        bus: Arc::new(bus.clone()),
        waker: waker.clone(),
        prompts,
    };
    // The work tools need the control plane and the plane needs the prompt source: the tools get
    // a plane with no prompts (they never claim a run).
    let bare = crate::control_plane(plane_ports(Arc::new(EmptyPromptSource)));
    let (prompts, tools) = crate::orchestrator::agent_ports(wiring, &bare).await?;
    let plane = crate::control_plane(plane_ports(prompts));
    let core = Core {
        plane,
        bus,
        waker,
        clock,
        tools: Some(tools),
    };
    Ok(assemble(core, parts, settings))
}

/// Opens the local orchestrator's state only to read and write its configuration (`fogon sync`):
/// nothing runs and no run is claimed.
///
/// # Errors
/// [`WorkError::Unavailable`] when the database cannot be opened.
pub async fn open_local_config(state_path: &Path) -> Result<LocalControl, WorkError> {
    let store: Arc<dyn WorkStore> = Arc::new(SqliteWorkStore::open(state_path).await?);
    let bus = LocalBus::default();
    let plane = crate::control_plane(Ports {
        store,
        clock: Arc::new(SystemClock),
        ids: Arc::new(UuidIds),
        bus: Arc::new(bus.clone()),
        waker: Arc::new(NotifyWaker::default()),
        prompts: Arc::new(EmptyPromptSource),
    });
    Ok(LocalControl::new(plane, bus))
}

/// Builds the local node over any store and clock (the end-to-end tests use the in-memory store)
/// and starts it: the control plane, the runtime's claim loop and heartbeat, and the lease sweep.
#[must_use]
pub fn build_local_over(
    store: Arc<dyn WorkStore>,
    clock: Arc<dyn Clock>,
    parts: RuntimeParts,
    settings: RuntimeSettings,
) -> LocalNode {
    let waker = Arc::new(NotifyWaker::default());
    let bus = LocalBus::default();
    let control_plane = crate::control_plane(Ports {
        store,
        clock: clock.clone(),
        ids: Arc::new(UuidIds),
        bus: Arc::new(bus.clone()),
        waker: waker.clone(),
        prompts: Arc::new(EmptyPromptSource),
    });
    assemble(
        Core {
            plane: control_plane,
            bus,
            waker,
            clock,
            tools: None,
        },
        parts,
        settings,
    )
}

/// What a local node is built around.
struct Core {
    plane: ControlPlane,
    bus: LocalBus,
    waker: Arc<NotifyWaker>,
    clock: Arc<dyn Clock>,
    tools: Option<Arc<dyn ToolHost>>,
}

fn assemble(core: Core, parts: RuntimeParts, settings: RuntimeSettings) -> LocalNode {
    let Core {
        plane: control_plane,
        bus,
        waker,
        clock,
        tools,
    } = core;
    let mut link = LocalLink::new(control_plane.clone(), &settings.name, waker);
    if let Some(tools) = tools {
        link = link.with_tools(tools);
    }
    let link = Arc::new(link);
    let report = settings.report.clone();
    let mut handle = start_runtime(link, parts, clock, settings);
    let sweeper = {
        let plane = control_plane.clone();
        let mut stopping = handle.stopping();
        tokio::spawn(async move {
            let mut ticks = interval(SWEEP_EVERY);
            loop {
                tokio::select! {
                    _ = stopping.changed() => return,
                    _ = ticks.tick() => {}
                }
                if let Err(error) = plane.sweep_leases().await {
                    report(&format!("lease sweep failed: {error}"));
                }
            }
        })
    };
    handle.adopt(sweeper);
    LocalNode {
        control: LocalControl::new(control_plane.clone(), bus),
        control_plane,
        handle,
    }
}
