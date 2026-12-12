//! The domain events of the orchestrator for `GET /v1/events` (D130): ordered `<epoch>-<seq>` ids,
//! a ring of the last events for replay, and a broadcast to the open streams. The hub is the
//! [`EventBus`] of the control plane, so what the use cases announce is what the streams send.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fogon_core::work::application::{DomainEvent, EventBus};
use fogon_core::work::domain::{RunId, TicketKey, WorkspaceName};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

/// How many events a reconnecting client can replay.
pub(crate) const RING: usize = 1024;
/// How many events a client may fall behind before it is told to resync.
pub(crate) const BACKLOG: usize = 256;
/// How many streams may be open at once.
pub(crate) const MAX_STREAMS: usize = 32;

/// What an event is about: the thing whose workspace decides who may see it (D140).
#[derive(Debug, Clone)]
pub(crate) enum Subject {
    Ticket(TicketKey),
    Run(RunId),
    /// An event that names its workspace itself (a runtime's).
    Workspace(WorkspaceName),
}

/// One event of the log; `data` is one line of JSON.
#[derive(Debug)]
pub(crate) struct Logged {
    pub(crate) seq: u64,
    pub(crate) kind: &'static str,
    pub(crate) data: String,
    pub(crate) subject: Subject,
}

/// How a new stream starts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// No resume point.
    Hello,
    /// A resume point that cannot be honored.
    Resync,
    /// A good resume point.
    Replay,
}

/// A stream's view of the log, taken under one lock.
pub(crate) struct Subscription {
    pub(crate) start: Start,
    pub(crate) newest: String,
    pub(crate) replay: Vec<Arc<Logged>>,
    pub(crate) live: broadcast::Receiver<Arc<Logged>>,
}

struct Inner {
    next_seq: u64,
    ring: VecDeque<Arc<Logged>>,
    live: broadcast::Sender<Arc<Logged>>,
}

/// The event log and bus.
pub struct EventHub {
    epoch: String,
    inner: Mutex<Inner>,
    open: AtomicUsize,
    stop: watch::Sender<bool>,
}

/// Counts one open stream while it lives.
pub(crate) struct StreamGuard(Arc<EventHub>);

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl std::fmt::Debug for EventHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventHub")
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}

impl EventHub {
    /// A hub with the given epoch (8 lowercase hex characters).
    #[must_use]
    pub fn with_epoch(epoch: &str) -> Self {
        Self {
            epoch: epoch.to_owned(),
            inner: Mutex::new(Inner {
                next_seq: 1,
                ring: VecDeque::new(),
                live: broadcast::channel(BACKLOG).0,
            }),
            open: AtomicUsize::new(0),
            stop: watch::channel(false).0,
        }
    }

    /// A hub with a random epoch, so an id of an earlier start is never mistaken for this one's.
    ///
    /// # Errors
    /// The text of the failure when the operating system has no randomness.
    pub fn new() -> Result<Self, String> {
        let mut bytes = [0_u8; 4];
        getrandom::fill(&mut bytes).map_err(|error| format!("cannot read randomness: {error}"))?;
        let mut epoch = String::new();
        for byte in bytes {
            let _ = write!(epoch, "{byte:02x}");
        }
        Ok(Self::with_epoch(&epoch))
    }

    /// The epoch.
    #[must_use]
    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    /// Ends every open stream (the server is stopping).
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }

    pub(crate) fn stopped(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    pub(crate) fn id(&self, seq: u64) -> String {
        format!("{}-{seq}", self.epoch)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds an event under the lock, so the order is the log's. Returns its seq.
    pub(crate) fn append(&self, kind: &'static str, data: &Value, subject: Subject) -> u64 {
        let mut inner = self.lock();
        let seq = inner.next_seq;
        inner.next_seq += 1;
        let event = Arc::new(Logged {
            seq,
            kind,
            data: data.to_string(),
            subject,
        });
        inner.ring.push_back(event.clone());
        if inner.ring.len() > RING {
            inner.ring.pop_front();
        }
        // Nobody listening is not a failure.
        let _ = inner.live.send(event);
        seq
    }

    pub(crate) fn newest(&self) -> String {
        let inner = self.lock();
        self.id(inner.next_seq - 1)
    }

    pub(crate) fn subscribe(&self, resume: Option<&str>) -> Subscription {
        let inner = self.lock();
        let newest = self.id(inner.next_seq - 1);
        let live = inner.live.subscribe();
        let (start, replay) = match resume {
            None => (Start::Hello, Vec::new()),
            Some(id) => match self.resume_point(id, &inner) {
                Some(after) => (
                    Start::Replay,
                    inner
                        .ring
                        .iter()
                        .filter(|event| event.seq > after)
                        .cloned()
                        .collect(),
                ),
                None => (Start::Resync, Vec::new()),
            },
        };
        Subscription {
            start,
            newest,
            replay,
            live,
        }
    }

    /// The seq to replay after, when `id` is of this epoch and inside the window.
    fn resume_point(&self, id: &str, inner: &Inner) -> Option<u64> {
        let (epoch, seq) = id.split_once('-')?;
        let well_formed = epoch.len() == 8
            && epoch
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && (1..=19).contains(&seq.len())
            && seq.bytes().all(|b| b.is_ascii_digit());
        if !well_formed || epoch != self.epoch {
            return None;
        }
        let after: u64 = seq.parse().ok()?;
        let first = inner.ring.front().map_or(inner.next_seq, |event| event.seq);
        (after + 1 >= first && after < inner.next_seq).then_some(after)
    }

    /// Counts a new stream, or `None` when [`MAX_STREAMS`] are open already.
    pub(crate) fn open_stream(self: &Arc<Self>) -> Option<StreamGuard> {
        self.open
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |open| {
                (open < MAX_STREAMS).then_some(open + 1)
            })
            .ok()
            .map(|_| StreamGuard(self.clone()))
    }
}

/// The JSON of a domain event, the `data` of its frame.
#[must_use]
pub(crate) fn event_json(event: &DomainEvent) -> Value {
    let kind = event.name();
    match event {
        DomainEvent::TicketCreated { ticket } => {
            json!({"type": kind, "ticket": ticket.to_string()})
        }
        DomainEvent::TicketStatusChanged { ticket, from, to } => json!({
            "type": kind, "ticket": ticket.to_string(),
            "from": from.as_str(), "to": to.as_str(),
        }),
        DomainEvent::MessageAdded { ticket, seq } => {
            json!({"type": kind, "ticket": ticket.to_string(), "seq": seq})
        }
        DomainEvent::RunQueued { run, ticket } => {
            json!({"type": kind, "run": run.to_string(), "ticket": ticket.to_string()})
        }
        DomainEvent::RunFinished { run, status } => {
            json!({"type": kind, "run": run.to_string(), "status": status.as_str()})
        }
        DomainEvent::RunStarted { run } | DomainEvent::ProblemReported { run } => {
            json!({"type": kind, "run": run.to_string()})
        }
        DomainEvent::RuntimeOnline { runtime, workspace }
        | DomainEvent::RuntimeOffline { runtime, workspace } => {
            json!({"type": kind, "runtime": runtime, "workspace": workspace.as_str()})
        }
    }
}

/// What an event is about.
fn subject_of(event: &DomainEvent) -> Subject {
    match event {
        DomainEvent::TicketCreated { ticket }
        | DomainEvent::TicketStatusChanged { ticket, .. }
        | DomainEvent::MessageAdded { ticket, .. }
        | DomainEvent::RunQueued { ticket, .. } => Subject::Ticket(ticket.clone()),
        DomainEvent::RunStarted { run }
        | DomainEvent::RunFinished { run, .. }
        | DomainEvent::ProblemReported { run } => Subject::Run(run.clone()),
        DomainEvent::RuntimeOnline { workspace, .. }
        | DomainEvent::RuntimeOffline { workspace, .. } => Subject::Workspace(workspace.clone()),
    }
}

impl EventBus for EventHub {
    fn publish(&self, event: DomainEvent) {
        self.append(event.name(), &event_json(&event), subject_of(&event));
    }
}

#[cfg(test)]
mod tests {
    use fogon_core::work::domain::{RunId, RunStatus};

    use super::*;

    fn finished(n: u32) -> DomainEvent {
        DomainEvent::RunFinished {
            run: RunId::new(format!("r{n}")),
            status: RunStatus::Succeeded,
        }
    }

    #[test]
    fn ids_are_ordered_and_a_resume_replays_what_came_after() {
        let hub = EventHub::with_epoch("0badcafe");
        for n in 1..=3 {
            hub.publish(finished(n));
        }
        let from_one = hub.subscribe(Some("0badcafe-1"));
        assert_eq!(from_one.start, Start::Replay);
        let seqs: Vec<u64> = from_one.replay.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [2, 3]);
        assert_eq!(hub.subscribe(None).start, Start::Hello);
        assert_eq!(hub.subscribe(None).newest, "0badcafe-3");
    }

    #[test]
    fn an_unusable_resume_point_is_a_resync() {
        let hub = EventHub::with_epoch("0badcafe");
        hub.publish(finished(1));
        for id in ["deadbeef-1", "0badcafe-9", "garbage", "0badcafe-x", ""] {
            assert_eq!(hub.subscribe(Some(id)).start, Start::Resync, "{id}");
        }
    }

    #[test]
    fn the_ring_forgets_the_oldest_and_the_streams_are_capped() {
        let hub = Arc::new(EventHub::with_epoch("0badcafe"));
        for n in 0..=u32::try_from(RING).expect("small") + 5 {
            hub.publish(finished(n));
        }
        assert_eq!(hub.subscribe(Some("0badcafe-1")).start, Start::Resync);
        let guards: Vec<_> = (0..MAX_STREAMS).filter_map(|_| hub.open_stream()).collect();
        assert_eq!(guards.len(), MAX_STREAMS);
        assert!(hub.open_stream().is_none());
        drop(guards);
        assert!(hub.open_stream().is_some());
    }

    #[test]
    fn runtime_events_name_the_runtime() {
        let json = event_json(&DomainEvent::RuntimeOnline {
            runtime: "mac".to_owned(),
            workspace: WorkspaceName::default(),
        });
        assert_eq!(
            (json["type"].as_str(), json["runtime"].as_str()),
            (Some("runtime.online"), Some("mac"))
        );
        let json = event_json(&DomainEvent::RuntimeOffline {
            runtime: "mac".to_owned(),
            workspace: WorkspaceName::new("acme").expect("name"),
        });
        assert_eq!(json["workspace"], "acme");
        assert_eq!(json["type"], "runtime.offline");
    }

    #[test]
    fn the_wire_json_of_an_event_names_its_type() {
        let json = event_json(&finished(7));
        assert_eq!(json["type"], "run.finished");
        assert_eq!(json["status"], "succeeded");
    }
}
