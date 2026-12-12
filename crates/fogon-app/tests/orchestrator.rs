//! The wired server end to end: SQLite state, the HTTP API on a real port, the client on top, and
//! the state surviving a restart.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use fogon_app::build_orchestrator_server;
use fogon_core::work::application::PostMessage;
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Origin, Project};
use fogon_orchestrator_client::{RuntimeClient, RuntimeSpec, Timeouts, UserClient};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

async fn start(
    path: &std::path::Path,
    admin: Option<&str>,
) -> (
    String,
    String,
    oneshot::Sender<()>,
    tokio::task::JoinHandle<()>,
) {
    let server = build_orchestrator_server(path, None).await.expect("server");
    let admin = match admin {
        Some(token) => token.to_owned(),
        None => server.bootstrap_admin("init").await.expect("admin"),
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        server
            .serve(listener, async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    (url, admin, stop, task)
}

#[tokio::test]
async fn the_server_runs_a_run_over_http_and_keeps_its_state_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let (url, admin, stop, task) = start(&path, None).await;
    let user = UserClient::new(&url, &admin).unwrap();
    user.apply_project(&Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    ))
    .await
    .unwrap();
    let registration = user.create_registration_token("boot", None).await.unwrap();
    let (link, _) = RuntimeClient::register(
        &url,
        &registration.token,
        &RuntimeSpec {
            name: "mac".to_owned(),
            labels: vec![],
            providers: vec!["claude-code".to_owned()],
            launchers: vec!["host".to_owned()],
            capacity: 1,
            public_key: None,
        },
        Timeouts::default(),
    )
    .await
    .unwrap();
    let posted = user
        .post_message(&PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "hello".to_owned(),
            submission_id: None,
            origin: Origin::Api,
        })
        .await
        .unwrap();
    assert_eq!(user.runs(&posted.ticket.key).await.unwrap().len(), 1);
    drop(link);
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("graceful stop")
        .unwrap();

    let (url, _, stop, task) = start(&path, Some(&admin)).await;
    let again = UserClient::new(&url, &admin).unwrap();
    again
        .check()
        .await
        .expect("the admin token survives the restart");
    let ticket = again.ticket(&posted.ticket.key).await.unwrap();
    assert_eq!(
        ticket.key, posted.ticket.key,
        "the data survives the restart"
    );
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("graceful stop")
        .unwrap();
}
