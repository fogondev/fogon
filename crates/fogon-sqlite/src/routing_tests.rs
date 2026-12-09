//! The routing state through its port (FOGO-174): watermark, queue and one row per activity.

use fogon_core::factory::application::sync_scope;
use fogon_core::factory::domain::{RemoteId, StateScope, Timestamp};
use fogon_core::workflow::application::{MoveRow, RoutingStore};

use crate::store::SqliteStateStore;

async fn store(dir: &tempfile::TempDir) -> SqliteStateStore {
    SqliteStateStore::open(&dir.path().join("state.db"))
        .await
        .expect("open")
}

fn scope(workspace: &str) -> StateScope {
    sync_scope("multica.test", workspace).unwrap()
}

fn issue(n: u32) -> (RemoteId, String) {
    (RemoteId::new(format!("i{n}")).unwrap(), format!("FOGO-{n}"))
}

fn row(activity: &str, issue: &RemoteId, outcome: &'static str) -> MoveRow {
    MoveRow {
        activity: activity.into(),
        issue: issue.clone(),
        actor: Some("a1".into()),
        at: Timestamp(5),
        outcome,
        rule: (outcome == "illegal_move").then(|| "a rule".into()),
    }
}

#[tokio::test]
async fn the_watermark_is_written_once_and_the_cursor_only_moves_forward() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir).await;
    let scope = scope("a");
    let first = store.begin(&scope, Timestamp(100)).await.unwrap();
    assert_eq!(
        (first.watermark, first.cursor),
        (Timestamp(100), Timestamp(100))
    );
    store
        .enqueue(&scope, &[], Timestamp(300), Timestamp(310))
        .await
        .unwrap();
    store
        .enqueue(&scope, &[], Timestamp(200), Timestamp(320))
        .await
        .unwrap();
    let later = store.begin(&scope, Timestamp(999)).await.unwrap();
    assert_eq!(
        (later.watermark, later.cursor),
        (Timestamp(100), Timestamp(300))
    );
    // Another scope has its own.
    let other = store.begin(&self::scope("b"), Timestamp(7)).await.unwrap();
    assert_eq!(other.watermark, Timestamp(7));
}

#[tokio::test]
async fn a_failed_issue_goes_to_the_back_and_counts_its_failures() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir).await;
    let scope = scope("a");
    store.begin(&scope, Timestamp(1)).await.unwrap();
    let issues: Vec<_> = (1..=3).map(issue).collect();
    store
        .enqueue(&scope, &issues, Timestamp(1), Timestamp(10))
        .await
        .unwrap();
    // Queuing again changes nothing: place and failures are kept.
    store
        .enqueue(&scope, &issues[..1], Timestamp(1), Timestamp(11))
        .await
        .unwrap();
    assert_eq!(
        store
            .fail(&scope, &issues[0].0, Timestamp(12))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .fail(&scope, &issues[0].0, Timestamp(13))
            .await
            .unwrap(),
        2
    );
    let queued = store.queued(&scope, 10).await.unwrap();
    let keys: Vec<_> = queued.iter().map(|q| q.key.as_str()).collect();
    assert_eq!(keys, ["FOGO-2", "FOGO-3", "FOGO-1"]);
    assert_eq!(queued[2].failures, 2);
    assert_eq!(
        store.queued(&scope, 2).await.unwrap().len(),
        2,
        "the limit holds"
    );
    assert_eq!(
        store
            .fail(&scope, &issue(9).0, Timestamp(14))
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn finishing_keeps_one_row_per_activity_and_takes_the_issue_off_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir).await;
    let scope = scope("a");
    store.begin(&scope, Timestamp(1)).await.unwrap();
    let (id, key) = issue(1);
    store
        .enqueue(&scope, &[(id.clone(), key)], Timestamp(1), Timestamp(2))
        .await
        .unwrap();
    let rows = [row("x1", &id, "allowed"), row("x2", &id, "illegal_move")];
    store.finish(&scope, &id, &rows).await.unwrap();
    assert_eq!(store.queued(&scope, 10).await.unwrap().len(), 0);
    // The same activity again, with another verdict: the first row stays.
    store
        .finish(&scope, &id, &[row("x1", &id, "illegal_move")])
        .await
        .unwrap();
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM routing_move")
        .fetch_one(store.pool())
        .await
        .unwrap();
    assert_eq!(count, 2);
    let first = sqlx::query_scalar::<_, String>(
        "SELECT outcome FROM routing_move WHERE activity_id = 'x1'",
    )
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(first, "allowed");
}
