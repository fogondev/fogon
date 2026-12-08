//! The event log of the local API: ordered `<epoch>-<seq>` ids, a ring of the last events for
//! replay, and a broadcast to the open streams (FOGO-85 "Event stream (the core)").

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use tokio::sync::broadcast;

/// How many events a reconnecting client can replay.
pub(crate) const RING: usize = 1024;
/// How many events a client may fall behind before it is told to resync.
pub(crate) const BACKLOG: usize = 256;
/// How many streams may be open at once.
pub(crate) const MAX_STREAMS: usize = 32;

/// One event of the log. `data` is one line of JSON.
#[derive(Debug)]
pub(crate) struct Event {
    /// Position in the log, from 1.
    pub(crate) seq: u64,
    /// The `event:` field.
    pub(crate) kind: &'static str,
    /// The `data:` field.
    pub(crate) data: String,
}

/// What a new stream starts with.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// No resume point: `hello`.
    Hello,
    /// A resume point that cannot be honored: `resync`.
    Resync,
    /// A good resume point: the events after it, then live ones.
    Replay,
}

/// A stream's view of the log, taken under one lock.
pub(crate) struct Subscription {
    /// How the stream starts.
    pub(crate) start: Start,
    /// The id of the newest event, or `<epoch>-0`: the `id` of `hello` and `resync`.
    pub(crate) newest: String,
    /// The `seq` of the newest event, 0 when the log is empty.
    pub(crate) last: u64,
    /// The events to send before the live ones.
    pub(crate) replay: Vec<Arc<Event>>,
    /// The live events, none of which is in `replay`.
    pub(crate) live: broadcast::Receiver<Arc<Event>>,
}

struct Inner {
    next_seq: u64,
    ring: VecDeque<Arc<Event>>,
    live: broadcast::Sender<Arc<Event>>,
}

/// The log. One per daemon, in every mode.
pub(crate) struct EventLog {
    epoch: String,
    inner: Mutex<Inner>,
    open: AtomicUsize,
}

/// Counts one open stream while it lives.
pub(crate) struct StreamGuard(Arc<EventLog>);

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl EventLog {
    /// A log with the given epoch (8 lowercase hex characters).
    pub(crate) fn with_epoch(epoch: String) -> Self {
        Self {
            epoch,
            inner: Mutex::new(Inner {
                next_seq: 1,
                ring: VecDeque::new(),
                live: broadcast::channel(BACKLOG).0,
            }),
            open: AtomicUsize::new(0),
        }
    }

    /// A log with a random epoch.
    pub(crate) fn new() -> Result<Self, String> {
        let mut bytes = [0_u8; 4];
        getrandom::fill(&mut bytes).map_err(|error| format!("cannot read randomness: {error}"))?;
        let mut epoch = String::new();
        for byte in bytes {
            let _ = write!(epoch, "{byte:02x}");
        }
        Ok(Self::with_epoch(epoch))
    }

    /// The epoch.
    pub(crate) fn epoch(&self) -> &str {
        &self.epoch
    }

    /// The wire id of `seq`.
    pub(crate) fn id(&self, seq: u64) -> String {
        format!("{}-{seq}", self.epoch)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds an event: assigns its id, keeps it in the ring (the oldest goes past 1,024) and sends
    /// it to the open streams, all under the lock so the order is the log's. Returns its `seq`.
    pub(crate) fn append(&self, kind: &'static str, data: &Value) -> u64 {
        let mut inner = self.lock();
        let seq = inner.next_seq;
        inner.next_seq += 1;
        let event = Arc::new(Event {
            seq,
            kind,
            data: data.to_string(),
        });
        inner.ring.push_back(event.clone());
        if inner.ring.len() > RING {
            inner.ring.pop_front();
        }
        // No receiver is not a failure: nobody is listening.
        let _ = inner.live.send(event);
        seq
    }

    /// The id of the newest event, or `<epoch>-0` when there is none.
    pub(crate) fn newest(&self) -> String {
        let inner = self.lock();
        self.id(inner.next_seq - 1)
    }

    /// Opens a stream's view: the events to replay and the live receiver, taken together.
    pub(crate) fn subscribe(&self, resume: Option<&str>) -> Subscription {
        let inner = self.lock();
        let last = inner.next_seq - 1;
        let live = inner.live.subscribe();
        let newest = self.id(last);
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
            last,
            replay,
            live,
        }
    }

    /// The `seq` to replay after, when `id` is of this epoch and inside the window.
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

    /// Counts a new stream, or `None` when 32 are open already.
    pub(crate) fn open_stream(self: &Arc<Self>) -> Option<StreamGuard> {
        let taken = self
            .open
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |open| {
                (open < MAX_STREAMS).then_some(open + 1)
            });
        taken.ok().map(|_| StreamGuard(self.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn log() -> Arc<EventLog> {
        Arc::new(EventLog::with_epoch("0badcafe".to_owned()))
    }

    fn fill(log: &EventLog, count: u64) {
        for n in 0..count {
            log.append("run.started", &json!({"n": n}));
        }
    }

    fn seqs(sub: &Subscription) -> Vec<u64> {
        sub.replay.iter().map(|event| event.seq).collect()
    }

    #[test]
    fn ids_start_at_one_and_the_ring_keeps_the_last_1024() {
        let log = log();
        assert_eq!(log.newest(), "0badcafe-0");
        fill(&log, 1030);
        assert_eq!(log.newest(), "0badcafe-1030");
        let sub = log.subscribe(Some("0badcafe-6"));
        assert_eq!(sub.start, Start::Replay);
        assert_eq!(seqs(&sub).len(), 1024);
        assert_eq!(seqs(&sub)[0], 7);
        // One before the oldest kept is too old.
        assert_eq!(log.subscribe(Some("0badcafe-5")).start, Start::Resync);
    }

    #[test]
    fn ac23_the_window_edges_and_bad_ids() {
        let log = log();
        assert_eq!(log.subscribe(None).start, Start::Hello);
        assert_eq!(log.subscribe(Some("0badcafe-0")).start, Start::Replay);
        assert_eq!(log.subscribe(Some("0badcafe-1")).start, Start::Resync);
        fill(&log, 3);
        let after_two = log.subscribe(Some("0badcafe-2"));
        assert_eq!(after_two.start, Start::Replay);
        assert_eq!(seqs(&after_two), vec![3]);
        let at_last = log.subscribe(Some("0badcafe-3"));
        assert_eq!(at_last.start, Start::Replay);
        assert!(at_last.replay.is_empty());
        assert_eq!(log.subscribe(Some("0badcafe-4")).start, Start::Resync);
        for bad in [
            "deadbeef-1",
            "0BADCAFE-1",
            "0badcafe-",
            "0badcafe-x",
            "0badcafe-+1",
            "0badcafe-99999999999999999999",
            "0badcafe-10000000000000000000",
            "0badcafe",
            "",
        ] {
            assert_eq!(log.subscribe(Some(bad)).start, Start::Resync, "{bad:?}");
        }
    }

    #[tokio::test]
    async fn ac24_a_receiver_that_lags_past_256_events_is_told_so() {
        let log = log();
        let mut sub = log.subscribe(None);
        fill(&log, 300);
        assert!(matches!(
            sub.live.recv().await,
            Err(broadcast::error::RecvError::Lagged(_))
        ));
        // It continues with the events still in the channel, in order.
        let next = sub.live.recv().await.expect("event");
        assert_eq!(next.seq, 45);
        assert_eq!(log.subscribe(Some("0badcafe-0")).replay.len(), 300);
    }

    #[tokio::test]
    async fn nothing_is_both_replayed_and_received_live() {
        let log = log();
        fill(&log, 2);
        let mut sub = log.subscribe(Some("0badcafe-1"));
        log.append("run.finished", &json!({}));
        assert_eq!(seqs(&sub), vec![2]);
        assert_eq!(sub.live.recv().await.expect("event").seq, 3);
    }

    #[test]
    fn ac25c_at_most_32_streams_and_a_closed_one_frees_its_place() {
        let log = log();
        let mut open: Vec<StreamGuard> = (0..MAX_STREAMS)
            .map(|_| log.open_stream().expect("room"))
            .collect();
        assert!(log.open_stream().is_none());
        open.pop();
        assert!(log.open_stream().is_some());
    }

    #[test]
    fn a_random_epoch_is_eight_hex_characters() {
        let epoch = EventLog::new().expect("log").epoch().to_owned();
        assert_eq!(epoch.len(), 8);
        assert!(
            epoch
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
    }
}
