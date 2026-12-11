//! `GET /v1/events`: hello, live frames, resume with `Last-Event-ID`, resync and the cap.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use common::{World, build, within, world};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Frame {
    id: String,
    event: String,
    data: Value,
}

struct Stream {
    body: Body,
    buffer: String,
}

impl Stream {
    async fn open(w: &World, last_event_id: Option<&str>) -> (StatusCode, Option<Self>) {
        let mut request = build(Method::GET, "/v1/events", Some(&w.user), None, None);
        if let Some(id) = last_event_id {
            request
                .headers_mut()
                .insert("last-event-id", id.parse().unwrap());
        }
        let response = w.router.clone().oneshot(request).await.expect("response");
        let status = response.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        (
            status,
            Some(Self {
                body: response.into_body(),
                buffer: String::new(),
            }),
        )
    }

    async fn next(&mut self) -> Frame {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                let field = |name: &str| {
                    block
                        .lines()
                        .find_map(|line| line.strip_prefix(name).map(|v| v.trim().to_owned()))
                };
                if let (Some(id), Some(event), Some(data)) =
                    (field("id:"), field("event:"), field("data:"))
                {
                    return Frame {
                        id,
                        event,
                        data: serde_json::from_str(&data).expect("json data"),
                    };
                }
                continue;
            }
            let frame = within(3_000, self.body.frame())
                .await
                .expect("the stream goes on")
                .expect("frame");
            if let Ok(data) = frame.into_data() {
                self.buffer += std::str::from_utf8(&data).expect("utf8");
            }
        }
    }
}

#[tokio::test]
async fn a_new_stream_says_hello_and_then_sends_what_happens() {
    let w = world().await;
    let (_, stream) = Stream::open(&w, None).await;
    let mut stream = stream.expect("open");
    let hello = stream.next().await;
    assert_eq!(
        (hello.event.as_str(), hello.id.as_str()),
        ("hello", "0badcafe-0")
    );
    assert_eq!(hello.data["epoch"], "0badcafe");
    let key = w.post_first_message("hello").await;
    let created = stream.next().await;
    assert_eq!(created.event, "ticket.created");
    assert_eq!(created.data["ticket"], key.as_str());
    assert_eq!(created.id, "0badcafe-1");
    let message = stream.next().await;
    assert_eq!(message.event, "message.added");
    let queued = stream.next().await;
    assert_eq!(
        (queued.event.as_str(), queued.data["type"].as_str()),
        ("run.queued", Some("run.queued"))
    );
}

#[tokio::test]
async fn a_resume_replays_what_the_client_missed_and_a_stranger_gets_resync() {
    let w = world().await;
    w.post_first_message("one").await;
    let newest = w.hub.epoch().to_owned();
    let (_, resumed) = Stream::open(&w, Some(&format!("{newest}-1"))).await;
    let mut resumed = resumed.expect("open");
    let first = resumed.next().await;
    assert_eq!(
        (first.event.as_str(), first.id.as_str()),
        ("message.added", "0badcafe-2")
    );
    assert_eq!(resumed.next().await.event, "run.queued");
    w.post_first_message("two").await;
    assert_eq!(
        resumed.next().await.event,
        "ticket.created",
        "then it goes live"
    );
    let (_, stranger) = Stream::open(&w, Some("deadbeef-1")).await;
    let resync = stranger.expect("open").next().await;
    assert_eq!(resync.event, "resync");
    let (_, garbage) = Stream::open(&w, Some("not an id")).await;
    assert_eq!(garbage.expect("open").next().await.event, "resync");
}

#[tokio::test]
async fn only_32_streams_are_open_at_once() {
    let w = world().await;
    let mut open = Vec::new();
    for _ in 0..32 {
        let (status, stream) = Stream::open(&w, None).await;
        assert_eq!(status, StatusCode::OK);
        let mut stream = stream.expect("stream");
        stream.next().await;
        open.push(stream);
    }
    let request = build(Method::GET, "/v1/events", Some(&w.user), None, None);
    let response = w.router.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&bytes).contains("too_many_streams"));
    drop(open);
    tokio::time::sleep(Duration::from_millis(100)).await;
    // A closed stream frees its place (the pump notices on its next send or close).
    w.post_first_message("tick").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(Stream::open(&w, None).await.0, StatusCode::OK);
}

#[tokio::test]
async fn stopping_the_hub_ends_the_streams_and_the_domain_events_carry_their_facts() {
    let w = world().await;
    let (_, stream) = Stream::open(&w, None).await;
    let mut stream = stream.expect("open");
    stream.next().await;
    let (runtime, _) = w.register("mac").await;
    assert_eq!(stream.next().await.event, "runtime.online");
    let key = w.post_first_message("hello").await;
    for _ in 0..3 {
        stream.next().await;
    }
    w.claim(&runtime).await;
    let status = stream.next().await;
    assert_eq!(status.event, "ticket.status_changed");
    assert_eq!(
        status.data,
        json!({"type": "ticket.status_changed", "ticket": key, "from": "todo", "to": "in_progress"})
    );
    w.hub.stop();
    let end = within(3_000, stream.body.frame()).await;
    assert!(end.is_none(), "the stream ended");
}

#[tokio::test]
async fn a_stream_ends_when_its_token_is_revoked() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.admin,
            Some(json!({"label": "app"})),
        )
        .await;
    let (id, secret) = (
        made.body["id"].as_str().unwrap().to_owned(),
        made.body["token"].as_str().unwrap().to_owned(),
    );
    let request = build(Method::GET, "/v1/events", Some(&secret), None, None);
    let response = w.router.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    // hello first
    let frame = within(3_000, body.frame())
        .await
        .expect("more")
        .expect("frame");
    assert!(frame.into_data().is_ok());
    let revoked = w
        .call(Method::DELETE, &format!("/v1/tokens/{id}"), &w.admin, None)
        .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let ended = within(8_000, async {
        while let Some(frame) = body.frame().await {
            frame.expect("frame");
        }
    })
    .await;
    let () = ended;
}

#[tokio::test]
async fn a_runtime_registering_and_leaving_is_announced() {
    let w = world().await;
    let (_, stream) = Stream::open(&w, None).await;
    let mut stream = stream.expect("open");
    stream.next().await; // hello
    let (token, id) = w.register("mac").await;
    let online = stream.next().await;
    assert_eq!(online.event, "runtime.online");
    assert_eq!(online.data["runtime"], "mac");
    let gone = w
        .call(
            Method::DELETE,
            &format!("/v1/runtimes/{id}"),
            &w.admin,
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let offline = stream.next().await;
    assert_eq!(offline.event, "runtime.offline");
    assert_eq!(offline.data["runtime"], "mac");
    let _ = token;
}
