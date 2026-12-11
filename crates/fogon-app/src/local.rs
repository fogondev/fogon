//! Local mode (D118, S5a): the orchestrator and one runtime in one process, joined in memory by
//! the same ports the remote mode uses. No second implementation: the control plane, the link,
//! the executor and the loop are the ones a deployed orchestrator and a remote runtime run.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::work::application::{
    Clock, ControlPlane, EmptyPromptSource, NoopEventBus, Ports, QueueWaker, WorkError, WorkStore,
};
use fogon_core::work::runtime::LocalLink;
use fogon_sqlite::SqliteWorkStore;
use tokio::sync::Notify;
use tokio::time::interval;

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

/// The local node: the control plane and the runtime that works for it.
pub struct LocalNode {
    /// The use cases of the control plane (post a message, list tickets, cancel).
    pub control_plane: ControlPlane,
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
    let control_plane = ControlPlane::new(Ports {
        store,
        clock: clock.clone(),
        ids: Arc::new(UuidIds),
        bus: Arc::new(NoopEventBus),
        waker: waker.clone(),
        prompts: Arc::new(EmptyPromptSource),
    });
    let link = Arc::new(LocalLink::new(control_plane.clone(), &settings.name, waker));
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
        control_plane,
        handle,
    }
}
