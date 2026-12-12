//! The port `fogond` reaches the orchestrator through (D124): the same scenario runs against the
//! in-process adapter and against the HTTP adapter over a real orchestrator router, so both give
//! the same answers and the same domain events.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use fogon_app::{
    ClaudeCodeSetup, LauncherKind, LocalControl, RuntimeSettings, SystemClock, build_local_over,
    build_orchestrator_server, claude_code_parts,
};
use fogon_claude_code::ClaudeCodeConfig;
use fogon_core::chat::control::{ControlApi, ControlEvent, ControlEvents};
use fogon_core::work::application::{CreateTicket, DomainEvent, PostMessage, TicketFilter};
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Origin, Project, TicketStatus};
use fogon_core::work::testing::InMemoryWorkStore;
use fogon_launcher::HostLauncher;
use fogon_orchestrator_client::{RemoteControl, UserClient};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

async fn next(events: &mut dyn ControlEvents) -> DomainEvent {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), events.next())
            .await
            .expect("an event in time")
            .expect("the stream")
            .expect("not closed");
        if let ControlEvent::Domain { event, .. } = event {
            return event;
        }
    }
}

/// A chat is a ticket thread: the first message opens a ticket and queues a run, the next one
/// continues the same ticket; every step is announced on the stream.
async fn scenario(control: &dyn ControlApi) {
    control
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    assert_eq!(control.projects().await.unwrap().len(), 1);
    let mut events = control.events(None).await.unwrap();
    let post = |ticket, text: &str| PostMessage {
        project: "fogon".to_owned(),
        ticket,
        text: text.to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    };
    let first = control.post_message(post(None, "hello")).await.unwrap();
    let key = first.ticket.key.clone();
    assert_eq!(key.to_string(), "FOGO-1");
    assert!(first.run.is_some());
    assert!(matches!(
        next(&mut *events).await,
        DomainEvent::TicketCreated { .. }
    ));
    assert!(matches!(
        next(&mut *events).await,
        DomainEvent::MessageAdded { seq: 1, .. }
    ));
    assert!(matches!(
        next(&mut *events).await,
        DomainEvent::RunQueued { .. }
    ));
    let thread = control.thread(&key, 0, 50).await.unwrap();
    assert_eq!(thread.len(), 1);
    assert_eq!(thread[0].text, "hello");
    assert_eq!(control.runs(&key).await.unwrap().len(), 1);
    assert_eq!(
        control.ticket(&key).await.unwrap().status,
        TicketStatus::Todo
    );
    let listed = control.tickets(&TicketFilter::default(), 10).await.unwrap();
    assert_eq!(listed.len(), 1);
    let backlog = control
        .create_ticket(CreateTicket {
            project: "fogon".to_owned(),
            title: "later".to_owned(),
            description: String::new(),
            origin: Origin::Api,
            send_to_work: false,
        })
        .await
        .unwrap();
    assert_eq!(backlog.ticket.status, TicketStatus::Backlog);
    let cancelled = control.cancel_ticket(&key).await.unwrap();
    assert_eq!(cancelled.status, TicketStatus::Cancelled);
}

#[tokio::test]
async fn the_in_process_adapter_answers_and_announces() {
    let dir = tempfile::tempdir().unwrap();
    let parts = claude_code_parts(ClaudeCodeSetup {
        root: dir.path().join("runtime"),
        repos: std::collections::BTreeMap::new(),
        launcher: LauncherKind::Host(HostLauncher::default()),
        claude: ClaudeCodeConfig::default(),
        git_env: Vec::new(),
    });
    // A runtime that runs no provider: the runs this scenario queues stay queued.
    let mut settings = RuntimeSettings::new("local");
    settings.providers.clear();
    let node = build_local_over(
        Arc::new(InMemoryWorkStore::default()),
        Arc::new(SystemClock),
        parts,
        settings,
    );
    let control: LocalControl = node.control.clone();
    scenario(&control).await;
    node.stop().await;
}

#[tokio::test]
async fn the_http_adapter_answers_and_announces_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let server = build_orchestrator_server(&dir.path().join("state.db"), None)
        .await
        .unwrap();
    let admin = server.bootstrap_admin("init").await.unwrap();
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
    let control = RemoteControl::new(UserClient::new(&url, &admin).unwrap());
    scenario(&control).await;
    let _ = stop.send(());
    let _ = task.await;
}
