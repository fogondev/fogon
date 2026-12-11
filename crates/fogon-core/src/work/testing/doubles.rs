use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};

use async_trait::async_trait;

use super::memory::InMemoryWorkStore;
use crate::work::application::{
    Clock, ControlPlane, DomainEvent, EmptyPromptSource, EventBus, IdSource, Ports, QueueWaker,
};
use crate::work::domain::{AgentProfile, KeyPrefix, Project};

/// A clock that only moves when told.
#[derive(Debug)]
pub struct FixedClock(AtomicI64);

impl FixedClock {
    /// A clock at `now_ms`.
    #[must_use]
    pub fn new(now_ms: i64) -> Self {
        Self(AtomicI64::new(now_ms))
    }

    /// Moves it forward.
    pub fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }

    /// Now.
    #[must_use]
    pub fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.now()
    }
}

/// Ids `id-000001`, `id-000002`, ...: unique, sortable and predictable.
#[derive(Debug, Default)]
pub struct SequentialIds(AtomicU64);

impl IdSource for SequentialIds {
    fn next_id(&self) -> String {
        format!("id-{:06}", self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

/// A bus that remembers what it was told.
#[derive(Debug, Default)]
pub struct RecordingBus(Mutex<Vec<DomainEvent>>);

impl RecordingBus {
    /// Everything published, in order.
    ///
    /// # Panics
    /// Never, short of a poisoned lock in a test that already failed.
    #[must_use]
    #[allow(clippy::unwrap_used)] // a double for tests
    pub fn events(&self) -> Vec<DomainEvent> {
        self.0.lock().unwrap().clone()
    }
}

impl EventBus for RecordingBus {
    #[allow(clippy::unwrap_used)] // a double for tests
    fn publish(&self, event: DomainEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// A waker that counts its wakes and never waits.
#[derive(Debug, Default)]
pub struct CountingWaker(AtomicUsize);

impl CountingWaker {
    /// How many times it was woken.
    #[must_use]
    pub fn wakes(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl QueueWaker for CountingWaker {
    fn wake(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    async fn wait(&self, _max_ms: u64) {}
}

/// A control plane over the doubles, with the project `fogon` (prefix `FOGO`) applied.
pub struct Harness {
    /// The use cases.
    pub plane: ControlPlane,
    /// The store behind them.
    pub store: Arc<InMemoryWorkStore>,
    /// The clock.
    pub clock: Arc<FixedClock>,
    /// The bus.
    pub bus: Arc<RecordingBus>,
    /// The waker.
    pub waker: Arc<CountingWaker>,
}

impl Harness {
    /// The default project: provider `claude-code`, one run at a time.
    #[must_use]
    pub fn new() -> Self {
        Self::with_profile(|_| {})
    }

    /// The default project with its profile adjusted.
    ///
    /// # Panics
    /// If the project cannot be applied, which the doubles never refuse.
    #[must_use]
    #[allow(clippy::expect_used)] // a double for tests
    pub fn with_profile(adjust: impl FnOnce(&mut AgentProfile)) -> Self {
        let store = Arc::new(InMemoryWorkStore::default());
        let clock = Arc::new(FixedClock::new(1_000_000));
        let bus = Arc::new(RecordingBus::default());
        let waker = Arc::new(CountingWaker::default());
        let plane = ControlPlane::new(Ports {
            store: store.clone(),
            clock: clock.clone(),
            ids: Arc::new(SequentialIds::default()),
            bus: bus.clone(),
            waker: waker.clone(),
            prompts: Arc::new(EmptyPromptSource),
        });
        let mut profile = AgentProfile::new("claude-code");
        adjust(&mut profile);
        let project = Project::new("fogon", KeyPrefix::new("FOGO").expect("prefix"), profile);
        block_on(plane.apply_project(project)).expect("apply the project");
        Self {
            plane,
            store,
            clock,
            bus,
            waker,
        }
    }
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs a future that never really waits (every double answers at once).
///
/// # Panics
/// If the future waits: a double never does.
#[allow(clippy::panic)] // a double for tests
pub fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let waker = std::task::Waker::noop();
    match future
        .as_mut()
        .poll(&mut std::task::Context::from_waker(waker))
    {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("a double never waits"),
    }
}
