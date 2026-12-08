//! `GET /v1/events`: what one open stream sends, from its first frame to its end.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::{broadcast, mpsc, watch};

use crate::events::{Event, EventLog, Start, StreamGuard, Subscription};

/// One frame of a stream: `id:`, `event:` and a one-line `data:`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) id: String,
    pub(crate) kind: &'static str,
    pub(crate) data: String,
}

fn frame_of(log: &EventLog, event: &Event) -> Frame {
    Frame {
        id: log.id(event.seq),
        kind: event.kind,
        data: event.data.clone(),
    }
}

/// Resolves when the daemon is stopping (or its stop channel is gone).
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopping| *stopping).await;
}

/// Sends a frame; false when the client is gone or the daemon is stopping.
async fn send(tx: &mpsc::Sender<Frame>, stop: &mut watch::Receiver<bool>, frame: Frame) -> bool {
    tokio::select! {
        sent = tx.send(frame) => sent.is_ok(),
        () = stopped(stop) => false,
    }
}

/// One open stream, until it ends.
pub(crate) struct Stream {
    pub(crate) log: Arc<EventLog>,
    pub(crate) subscription: Subscription,
    /// The data of `hello`.
    pub(crate) hello: Value,
    pub(crate) tx: mpsc::Sender<Frame>,
    pub(crate) stop: watch::Receiver<bool>,
    /// Keeps the stream counted until it ends.
    pub(crate) guard: StreamGuard,
}

/// Feeds `tx` with the stream: `hello` or `resync` or the replay first, then the live events. A
/// receiver that lags is sent `resync` and goes on with the next event it gets. Ends, and so
/// ends the response, when the client goes away or the daemon stops.
pub(crate) async fn pump(stream: Stream) {
    let Stream {
        log,
        subscription,
        hello,
        tx,
        mut stop,
        guard: _guard,
    } = stream;
    let Subscription {
        start,
        newest,
        replay,
        mut live,
        ..
    } = subscription;
    let first = match start {
        Start::Hello => Some(Frame {
            id: newest,
            kind: "hello",
            data: hello.to_string(),
        }),
        Start::Resync => Some(Frame {
            id: newest,
            kind: "resync",
            data: "{}".to_owned(),
        }),
        Start::Replay => None,
    };
    for frame in first
        .into_iter()
        .chain(replay.iter().map(|event| frame_of(&log, event)))
    {
        if !send(&tx, &mut stop, frame).await {
            return;
        }
    }
    loop {
        let frame = tokio::select! {
            () = stopped(&mut stop) => return,
            () = tx.closed() => return,
            received = live.recv() => match received {
                Ok(event) => frame_of(&log, &event),
                Err(broadcast::error::RecvError::Lagged(_)) => Frame {
                    id: log.newest(),
                    kind: "resync",
                    data: "{}".to_owned(),
                },
                Err(broadcast::error::RecvError::Closed) => return,
            },
        };
        if !send(&tx, &mut stop, frame).await {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    fn open(
        log: &Arc<EventLog>,
        resume: Option<&str>,
    ) -> (mpsc::Receiver<Frame>, watch::Sender<bool>) {
        let (tx, rx) = mpsc::channel(4);
        let (stop_tx, stop_rx) = watch::channel(false);
        let guard = log.open_stream().expect("room");
        tokio::spawn(pump(Stream {
            log: log.clone(),
            subscription: log.subscribe(resume),
            hello: json!({"epoch": log.epoch()}),
            tx,
            stop: stop_rx,
            guard,
        }));
        (rx, stop_tx)
    }

    #[tokio::test]
    async fn ac24_a_client_that_lags_gets_resync_then_the_newer_events() {
        let log = Arc::new(EventLog::with_epoch("0badcafe".to_owned()));
        // Not read while 300 events are appended: the channel holds 256 of them.
        let (mut rx, _stop) = open(&log, None);
        for n in 0..300 {
            log.append("run.started", &json!({"n": n}));
        }
        let mut frames = Vec::new();
        while let Ok(Some(frame)) =
            tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
        {
            frames.push(frame);
        }
        assert_eq!(frames[0].kind, "hello");
        assert_eq!(frames[0].id, "0badcafe-0");
        assert_eq!(frames[1].kind, "resync");
        assert_eq!(frames[1].id, "0badcafe-300");
        let ids: Vec<&str> = frames[2..].iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids.len(), 256);
        assert_eq!(ids[0], "0badcafe-45");
        assert_eq!(ids[255], "0badcafe-300");
    }

    #[tokio::test]
    async fn a_replay_comes_before_the_live_events_and_the_stop_ends_the_stream() {
        let log = Arc::new(EventLog::with_epoch("0badcafe".to_owned()));
        for _ in 0..3 {
            log.append("run.started", &json!({}));
        }
        let (mut rx, stop) = open(&log, Some("0badcafe-1"));
        assert_eq!(rx.recv().await.expect("frame").id, "0badcafe-2");
        assert_eq!(rx.recv().await.expect("frame").id, "0badcafe-3");
        log.append("run.finished", &json!({}));
        assert_eq!(rx.recv().await.expect("frame").kind, "run.finished");
        stop.send(true).expect("stop");
        assert!(rx.recv().await.is_none(), "the stream ended");
        // The guard is released when the stream ends.
        for _ in 0..50 {
            if log.open_stream().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
