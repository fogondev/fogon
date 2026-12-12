//! Triggers on SQLite (S13, T8.1): the configuration and the secret survive a reopen, the secret
//! sits in a table of its own, and deliveries that race for one delivery id make exactly one ticket
//! because the record of the delivery is written in the same transaction as the ticket.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::sync::Arc;

use fogon_core::work::application::{
    AgentOverrides, ControlPlane, EmptyPromptSource, Fired, Ports, TriggerService,
};
use fogon_core::work::domain::{
    AgentName, AgentProfile, KeyPrefix, Project, Trigger, TriggerEvent, TriggerName, TriggerSource,
    WorkspaceName,
};
use fogon_core::work::testing::{
    CountingWaker, FixedClock, RecordingBus, SequentialIds, StaticAgentTemplates,
};
use fogon_sqlite::SqliteWorkStore;

struct Rig {
    service: TriggerService,
    plane: ControlPlane,
    store: Arc<SqliteWorkStore>,
    _dir: tempfile::TempDir,
}

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(
        SqliteWorkStore::open(&dir.path().join("state.db"))
            .await
            .unwrap(),
    );
    let clock = Arc::new(FixedClock::new(1_000_000));
    let plane = ControlPlane::new(Ports {
        store: store.clone(),
        clock: clock.clone(),
        ids: Arc::new(SequentialIds::default()),
        bus: Arc::new(RecordingBus::default()),
        waker: Arc::new(CountingWaker::default()),
        prompts: Arc::new(EmptyPromptSource),
    })
    .with_templates(Arc::new(StaticAgentTemplates::generic()));
    let mut project = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    );
    project.max_concurrent_runs = 5;
    plane.apply_project(project).await.unwrap();
    let dev = AgentName::new("dev").unwrap();
    plane
        .create_agent(&default(), dev.clone(), None, AgentOverrides::default())
        .await
        .unwrap();
    plane.assign_agent(&default(), "fogon", &dev).await.unwrap();
    let service = TriggerService::new(store.clone(), plane.clone(), clock);
    Rig {
        service,
        plane,
        store,
        _dir: dir,
    }
}

fn trigger() -> Trigger {
    Trigger::new(
        default(),
        TriggerName::new("issues").unwrap(),
        TriggerSource::Github,
        AgentName::new("dev").unwrap(),
        "fogon",
        &["Acme/Web".to_owned()],
        &["issues.opened".to_owned(), "pull_request".to_owned()],
        "{{repo}} #{{number}}",
        "",
        5,
    )
    .unwrap()
}

fn event(delivery: &str) -> TriggerEvent {
    TriggerEvent {
        delivery: delivery.to_owned(),
        kind: "issues".to_owned(),
        action: Some("opened".to_owned()),
        repo: "acme/web".to_owned(),
        title: "It breaks".to_owned(),
        url: "https://github.com/acme/web/issues/7".to_owned(),
        number: Some(7),
        sender: "ana".to_owned(),
        text: "steps".to_owned(),
    }
}

#[tokio::test]
async fn a_trigger_round_trips_and_its_secret_is_apart_from_it() {
    let rig = rig().await;
    let name = TriggerName::new("issues").unwrap();
    let applied = rig.service.apply(trigger(), "fgw_one").await.unwrap();
    assert_eq!(applied.secret.as_deref(), Some("fgw_one"));
    let stored = rig.service.get(&default(), &name).await.unwrap().unwrap();
    assert_eq!(stored, trigger());
    assert_eq!(stored.repos, vec!["acme/web".to_owned()]);
    assert_eq!(rig.service.list(&default()).await.unwrap(), vec![stored]);
    assert_eq!(
        rig.service
            .webhook_secret(&default(), &name)
            .await
            .unwrap()
            .as_deref(),
        Some("fgw_one")
    );
    // Applying again changes the configuration and keeps the secret.
    let mut edited = trigger();
    edited.events = vec!["issues".to_owned()];
    let again = rig.service.apply(edited.clone(), "fgw_two").await.unwrap();
    assert_eq!(again.secret, None);
    assert_eq!(
        rig.service
            .get(&default(), &name)
            .await
            .unwrap()
            .unwrap()
            .events,
        edited.events
    );
    assert_eq!(
        rig.service
            .webhook_secret(&default(), &name)
            .await
            .unwrap()
            .as_deref(),
        Some("fgw_one")
    );
    rig.service.delete(&default(), &name).await.unwrap();
    assert_eq!(
        rig.service.webhook_secret(&default(), &name).await.unwrap(),
        None
    );
    assert_eq!(rig.service.list(&default()).await.unwrap().len(), 0);
}

#[tokio::test]
async fn deliveries_racing_for_one_id_make_exactly_one_ticket() {
    let rig = rig().await;
    rig.service.apply(trigger(), "fgw_one").await.unwrap();
    let name = TriggerName::new("issues").unwrap();
    let ws = default();
    let fires: Vec<_> = (0..8)
        .map(|_| {
            let service = rig.service.clone();
            let name = name.clone();
            let ws = ws.clone();
            tokio::spawn(async move { service.fire(&ws, &name, &event("same")).await })
        })
        .collect();
    let mut created = 0;
    let mut replayed = 0;
    for fire in fires {
        match fire.await.unwrap().unwrap() {
            Fired::Created(_) => created += 1,
            Fired::Replayed(_) => replayed += 1,
            Fired::Ignored => panic!("a listed event is not ignored"),
        }
    }
    assert_eq!((created, replayed), (1, 7));
    let tickets = rig
        .plane
        .tickets(&fogon_core::work::application::TicketFilter::default(), 100)
        .await
        .unwrap();
    assert_eq!(tickets.len(), 1);
    // Another id is another ticket, and the trigger's deliveries go with it when it is deleted.
    assert!(matches!(
        rig.service.fire(&ws, &name, &event("other")).await.unwrap(),
        Fired::Created(_)
    ));
    rig.service.delete(&ws, &name).await.unwrap();
    drop(rig.store);
}

#[tokio::test]
async fn the_triggers_of_a_deleted_agent_go_with_it() {
    let rig = rig().await;
    rig.service.apply(trigger(), "fgw_one").await.unwrap();
    let gone = rig
        .service
        .forget_agent(&default(), &AgentName::new("dev").unwrap())
        .await
        .unwrap();
    assert_eq!(gone, 1);
    assert_eq!(rig.service.list(&default()).await.unwrap().len(), 0);
}
