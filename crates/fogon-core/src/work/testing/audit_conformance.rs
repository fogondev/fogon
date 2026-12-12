//! The conformance suite of [`AuditLog`]: the same cases against the in-memory double and the SQL
//! adapters. Call [`run_all`] with a function that makes a fresh, empty log.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // assertions of a test suite

use std::future::Future;

use crate::work::application::{Actor, ActorKind, AuditEntry, AuditLog, AuditOutcome, AuditQuery};
use crate::work::domain::WorkspaceName;

/// Runs every case, each on a fresh log from `make`.
pub async fn run_all<S, F, Fut>(make: F)
where
    S: AuditLog,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    an_entry_round_trips(&make().await).await;
    entries_come_newest_first_and_page_by_id(&make().await).await;
    a_workspace_sees_only_its_entries_and_the_operator_level_ones_on_request(&make().await).await;
}

fn ws(name: &str) -> WorkspaceName {
    WorkspaceName::new(name).expect("workspace name")
}

fn entry(at: i64, workspace: Option<&str>, action: &str) -> AuditEntry {
    AuditEntry {
        id: 0,
        at,
        workspace: workspace.map(ws),
        actor: Actor {
            kind: ActorKind::Admin,
            id: "tok-1".to_owned(),
            label: "alice".to_owned(),
        },
        action: action.to_owned(),
        subject: "reviewer".to_owned(),
        outcome: AuditOutcome::Ok,
    }
}

fn query(
    workspace: &str,
    with_operator_level: bool,
    before: Option<u64>,
    limit: u32,
) -> AuditQuery {
    AuditQuery {
        workspace: ws(workspace),
        with_operator_level,
        before,
        limit,
    }
}

async fn an_entry_round_trips(log: &impl AuditLog) {
    let mut refused = entry(5, Some("acme"), "agent.delete");
    refused.outcome = AuditOutcome::Refused(403);
    refused.actor.kind = ActorKind::Member;
    log.append(&refused).await.expect("append");
    let page = log
        .list(&query("acme", false, None, 10))
        .await
        .expect("list");
    assert_eq!(page.len(), 1);
    assert!(page[0].id > 0, "the store assigns an id");
    refused.id = page[0].id;
    assert_eq!(page[0], refused);
}

async fn entries_come_newest_first_and_page_by_id(log: &impl AuditLog) {
    for at in 1..=5 {
        log.append(&entry(at, Some("acme"), &format!("a.{at}")))
            .await
            .expect("append");
    }
    let first = log
        .list(&query("acme", false, None, 2))
        .await
        .expect("list");
    let names: Vec<_> = first.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(names, ["a.5", "a.4"]);
    let next = log
        .list(&query("acme", false, Some(first[1].id), 10))
        .await
        .expect("list");
    let names: Vec<_> = next.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(names, ["a.3", "a.2", "a.1"]);
}

async fn a_workspace_sees_only_its_entries_and_the_operator_level_ones_on_request(
    log: &impl AuditLog,
) {
    log.append(&entry(1, Some("acme"), "acme.one"))
        .await
        .expect("append");
    log.append(&entry(2, Some("other"), "other.one"))
        .await
        .expect("append");
    log.append(&entry(3, None, "workspace.create"))
        .await
        .expect("append");
    let acme = log
        .list(&query("acme", false, None, 10))
        .await
        .expect("list");
    assert_eq!(acme.len(), 1);
    assert_eq!(acme[0].action, "acme.one");
    let with = log
        .list(&query("acme", true, None, 10))
        .await
        .expect("list");
    let names: Vec<_> = with.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(names, ["workspace.create", "acme.one"]);
    assert_eq!(with[0].workspace, None);
}
