//! The gateway of the agent's tools: auth by the secret of the run, relay through the link.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::sync::Arc;

use async_trait::async_trait;
use fogon_core::work::application::{NoopQueueWaker, PostMessage, ToolHost};
use fogon_core::work::domain::{ClaimRequest, Origin, Run, RunId};
use fogon_core::work::runtime::{LocalLink, RuntimeLink, ToolCall, ToolGateway, ToolReply};
use fogon_core::work::testing::Harness;
use fogon_launcher::Gateway;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct Echo;

#[async_trait]
impl ToolHost for Echo {
    async fn call(&self, run: &Run, call: &ToolCall) -> ToolReply {
        ToolReply {
            content: format!("{}|{}|{}", run.id, call.tool, call.arguments),
            is_error: call.tool == "fails",
        }
    }
}

struct World {
    gateway: Gateway,
    run: RunId,
    harness: Harness,
}

async fn world() -> World {
    let harness = Harness::new();
    harness
        .plane
        .post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "x".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        })
        .await
        .unwrap();
    let task = harness
        .plane
        .claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
        })
        .await
        .unwrap()
        .unwrap();
    let link: Arc<dyn RuntimeLink> = Arc::new(
        LocalLink::new(harness.plane.clone(), "local", Arc::new(NoopQueueWaker))
            .with_tools(Arc::new(Echo)),
    );
    let gateway = Gateway::start(link, "127.0.0.1:0".parse().unwrap(), "127.0.0.1")
        .await
        .unwrap();
    World {
        gateway,
        run: task.run.id,
        harness,
    }
}

async fn post(world: &World, path: &str, run: &str, secret: &str, body: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(world.gateway.local_addr())
        .await
        .unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\nX-Fogon-Run: {run}\r\nAuthorization: Bearer {secret}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    let json = answer.split("\r\n\r\n").nth(1).unwrap();
    (status, serde_json::from_str(json).unwrap())
}

#[tokio::test]
async fn a_call_with_the_secret_of_the_run_reaches_the_tool_host_through_the_link() {
    let world = world().await;
    let access = world.gateway.open(&world.run);
    assert!(access.url.starts_with("http://127.0.0.1:"));
    assert_eq!(access.secret.len(), 64);
    let (status, body) = post(
        &world,
        "/tools/get_ticket",
        world.run.as_str(),
        &access.secret,
        r#"{"a":1}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["is_error"], false);
    assert_eq!(
        body["content"],
        format!("{}|get_ticket|{{\"a\":1}}", world.run)
    );
    let (_, failing) = post(
        &world,
        "/tools/fails",
        world.run.as_str(),
        &access.secret,
        "{}",
    )
    .await;
    assert_eq!(failing["is_error"], true);
}

#[tokio::test]
async fn every_run_gets_its_own_random_secret_and_one_run_cannot_use_another() {
    let world = world().await;
    let other = RunId::new("another-run");
    let mine = world.gateway.open(&world.run);
    let theirs = world.gateway.open(&other);
    assert_ne!(mine.secret, theirs.secret);
    let (status, _) = post(
        &world,
        "/tools/get_ticket",
        world.run.as_str(),
        &theirs.secret,
        "{}",
    )
    .await;
    assert_eq!(status, 401, "another run's secret does not open this run");
    let (status, _) = post(
        &world,
        "/tools/get_ticket",
        other.as_str(),
        &mine.secret,
        "{}",
    )
    .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_wrong_missing_or_revoked_secret_is_refused_before_anything_runs() {
    let world = world().await;
    let access = world.gateway.open(&world.run);
    for (run, secret) in [
        (world.run.as_str(), "nope"),
        (world.run.as_str(), ""),
        ("unknown", access.secret.as_str()),
    ] {
        let (status, body) = post(&world, "/tools/get_ticket", run, secret, "{}").await;
        assert_eq!(status, 401, "{run}/{secret}");
        assert!(body["error"].is_string());
    }
    assert_eq!(world.gateway.open_runs(), 1);
    world.gateway.revoke(&world.run);
    assert_eq!(world.gateway.open_runs(), 0);
    let (status, _) = post(
        &world,
        "/tools/get_ticket",
        world.run.as_str(),
        &access.secret,
        "{}",
    )
    .await;
    assert_eq!(status, 401, "the secret died with the run");
}

#[tokio::test]
async fn only_well_formed_tool_calls_are_served() {
    let world = world().await;
    let access = world.gateway.open(&world.run);
    for path in ["/tools/Get-Ticket", "/tools/", "/other", "/tools/a/b"] {
        let (status, _) = post(&world, path, world.run.as_str(), &access.secret, "{}").await;
        assert_eq!(status, 404, "{path}");
    }
    // The length is refused from the head alone: the body is never read.
    let mut stream = TcpStream::connect(world.gateway.local_addr())
        .await
        .unwrap();
    let head = format!(
        "POST /tools/get_ticket HTTP/1.1\r\nX-Fogon-Run: {}\r\nAuthorization: Bearer {}\r\nContent-Length: 307200\r\n\r\n",
        world.run, access.secret
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    let mut stream = TcpStream::connect(world.gateway.local_addr())
        .await
        .unwrap();
    stream
        .write_all(b"GET /tools/get_ticket HTTP/1.1\r\n\r\n")
        .await
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 405"), "{answer}");
}

#[tokio::test]
async fn a_run_the_runtime_does_not_hold_is_a_tool_error_not_a_crash() {
    let world = world().await;
    // The run is cancelled and its lease released: the link answers lease lost.
    world.harness.plane.release_runtime("local").await.unwrap();
    let access = world.gateway.open(&world.run);
    let (status, body) = post(
        &world,
        "/tools/get_ticket",
        world.run.as_str(),
        &access.secret,
        "{}",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["is_error"], true);
    assert!(body["content"].as_str().unwrap().contains("did not answer"));
}

/// A client that sends a head with no end must cost the gateway a bounded read, not memory
/// without limit: the connection is answered or closed long before the 64 MB are sent.
#[tokio::test]
async fn an_endless_header_line_is_cut_off_after_a_bounded_read() {
    let world = world().await;
    let stream = TcpStream::connect(world.gateway.local_addr())
        .await
        .unwrap();
    let (mut read, mut write) = stream.into_split();
    let attack = tokio::spawn(async move {
        let chunk = vec![b'a'; 64 * 1024];
        let mut sent = 0_usize;
        if write
            .write_all(b"POST /tools/x HTTP/1.1\r\nX-Junk: ")
            .await
            .is_err()
        {
            return sent;
        }
        for _ in 0..1024 {
            if write.write_all(&chunk).await.is_err() {
                break;
            }
            sent += chunk.len();
        }
        sent
    });
    let mut answer = Vec::new();
    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        read.read_to_end(&mut answer),
    )
    .await;
    assert!(outcome.is_ok(), "the gateway kept reading an endless line");
    let text = String::from_utf8_lossy(&answer);
    assert!(
        answer.is_empty() || text.starts_with("HTTP/1.1 431"),
        "{text}"
    );
    let sent = tokio::time::timeout(std::time::Duration::from_secs(10), attack)
        .await
        .expect("the writer stopped")
        .unwrap();
    assert!(
        sent < 32 * 1024 * 1024,
        "the gateway let {sent} bytes of one line through"
    );
}

/// The gateway serves a small number of connections at once; one more is refused at once and a
/// freed slot is usable again.
#[tokio::test]
async fn connections_are_capped_and_a_closed_one_frees_its_slot() {
    let world = world().await;
    let mut idle = Vec::new();
    for _ in 0..fogon_launcher::gateway::MAX_CONNECTIONS {
        idle.push(
            TcpStream::connect(world.gateway.local_addr())
                .await
                .unwrap(),
        );
    }
    // Let the gateway accept every idle one before the next arrives.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut extra = TcpStream::connect(world.gateway.local_addr())
        .await
        .unwrap();
    let mut answer = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        extra.read_to_end(&mut answer),
    )
    .await
    .expect("refused at once")
    .ok();
    assert!(
        String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 503"),
        "{}",
        String::from_utf8_lossy(&answer)
    );
    drop(idle);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let (status, _) = post(&world, "/tools/echo", "nope", "nope", "{}").await;
    assert_eq!(status, 401, "a freed slot serves again");
}
