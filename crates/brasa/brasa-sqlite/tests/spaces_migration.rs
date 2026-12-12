//! D146: the spaces from before workspaces (`shop`) move to `default/shop`, once, atomically.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::path::Path;

use brasa_core::application::ports::{EventQuery, MemoryStore, Quarantined, Query};
use brasa_core::domain::{
    AgentId, ArchiveReason, EventKind, Evidence, NewEntry, NewEvent, OutcomeId, OutcomeKind,
    ProfileId, Provenance, SpaceId, TaskId, Tier, Timestamp,
};
use brasa_sqlite::SqliteStore;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

const TABLES: [&str; 4] = ["entries", "archive", "events", "quarantine"];

fn space(name: &str) -> SpaceId {
    SpaceId::new(name).unwrap()
}

fn entry(space_name: &str, text: &str) -> NewEntry {
    NewEntry {
        space: space(space_name),
        profile: ProfileId::new("alpha").unwrap(),
        tier: Tier::Semantic,
        text: text.into(),
        provenance: Provenance {
            agent: Some(AgentId::new("dev-1").unwrap()),
            task: Some(TaskId::new("t1").unwrap()),
            tainted: false,
        },
        evidence: vec![Evidence {
            task: TaskId::new("t1").unwrap(),
            outcome: OutcomeId::new("t1-ci").unwrap(),
            kind: OutcomeKind::Ci,
        }],
        supersedes: vec![],
        created_at: Timestamp::from_unix(1),
        valid_until: None,
    }
}

/// Fills `space_name` with one row in every table that has a space column.
async fn fill(store: &SqliteStore, space_name: &str) {
    let live = store
        .insert(entry(space_name, &format!("live in {space_name}")))
        .await
        .unwrap();
    let dead = store
        .insert(entry(space_name, &format!("dead in {space_name}")))
        .await
        .unwrap();
    store
        .archive(
            &space(space_name),
            &dead.id,
            ArchiveReason::Forgotten,
            Timestamp::from_unix(2),
        )
        .await
        .unwrap();
    store
        .record(NewEvent {
            space: space(space_name),
            kind: EventKind::Written,
            entry: Some(live.id),
            task: Some(TaskId::new("t1").unwrap()),
            actor: "brasa".into(),
            detail: format!("detail of {space_name}"),
            at: Timestamp::from_unix(3),
        })
        .await
        .unwrap();
    store
        .quarantine(Quarantined {
            space: space(space_name),
            profile: ProfileId::new("alpha").unwrap(),
            text: format!("candidate of {space_name}"),
            task: None,
            about: None,
            evidence: vec![],
            reason: "why".into(),
            at: Timestamp::from_unix(4),
        })
        .await
        .unwrap();
}

type Contents = (Vec<String>, Vec<String>, Vec<String>, Vec<String>);

/// What a space holds: live texts, archived texts, event details, quarantined texts.
async fn contents(store: &SqliteStore, name: &str) -> Contents {
    let s = space(name);
    let live = store
        .find(&Query::space(s.clone(), 50))
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.text)
        .collect();
    let archived = store
        .archived(&s, None, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|a| a.entry.text)
        .collect();
    let events = store
        .events(&EventQuery {
            space: s.clone(),
            entry: None,
            task: None,
            kinds: vec![],
            limit: 50,
        })
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event.detail)
        .collect();
    let quarantined = store
        .quarantined(&s, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|q| q.text)
        .collect();
    (live, archived, events, quarantined)
}

async fn raw(path: &Path) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(SqliteConnectOptions::new().filename(path))
        .await
        .unwrap()
}

async fn count(pool: &sqlx::SqlitePool, table: &str, filter: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} {filter}"
    )))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A store as the version before D146 left it: `shop`, `cart` and `acme/shop`, all full.
async fn legacy_store(path: &Path) {
    let store = SqliteStore::open(path).await.unwrap();
    for name in ["shop", "cart", "acme/shop"] {
        fill(&store, name).await;
    }
    store.close().await;
    set_version(path, 1).await;
}

async fn set_version(path: &Path, version: u8) {
    let pool = raw(path).await;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA user_version = {version}"
    )))
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
}

#[tokio::test]
async fn legacy_spaces_move_to_default_with_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.db");
    legacy_store(&path).await;
    let pool = raw(&path).await;
    let mut before = vec![];
    for table in TABLES {
        before.push(count(&pool, table, "").await);
    }
    pool.close().await;

    let store = SqliteStore::open(&path).await.unwrap();
    assert_eq!(store.schema_version().await.unwrap(), 2);
    for (old, new) in [("shop", "default/shop"), ("cart", "default/cart")] {
        assert_eq!(
            contents(&store, new).await,
            (
                vec![format!("live in {old}")],
                vec![format!("dead in {old}")],
                vec![format!("detail of {old}")],
                vec![format!("candidate of {old}")],
            ),
            "{new}"
        );
        assert_eq!(contents(&store, old).await, Contents::default(), "{old}");
    }
    // A space that already has a workspace is left alone.
    assert_eq!(
        contents(&store, "acme/shop").await.0,
        vec!["live in acme/shop".to_owned()]
    );
    assert_eq!(
        contents(&store, "default/acme/shop").await,
        Contents::default()
    );
    store.close().await;

    let pool = raw(&path).await;
    for (table, expected) in TABLES.into_iter().zip(before) {
        assert_eq!(count(&pool, table, "").await, expected, "{table}");
    }
    // The event log is still append-only.
    let error = sqlx::query("UPDATE events SET detail = 'x'")
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("append-only"), "{error}");
    pool.close().await;
}

#[tokio::test]
async fn running_the_move_twice_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.db");
    legacy_store(&path).await;
    let store = SqliteStore::open(&path).await.unwrap();
    let once = contents(&store, "default/shop").await;
    store.close().await;
    // Forget that it ran: the move itself must do nothing to spaces that already moved.
    set_version(&path, 1).await;
    let store = SqliteStore::open(&path).await.unwrap();
    assert_eq!(contents(&store, "default/shop").await, once);
    assert_eq!(
        contents(&store, "default/default/shop").await,
        Contents::default()
    );
    assert_eq!(store.schema_version().await.unwrap(), 2);
}

#[tokio::test]
async fn a_failure_in_the_middle_leaves_the_store_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.db");
    legacy_store(&path).await;
    let pool = raw(&path).await;
    // The last table to move refuses: what moved before it must roll back.
    sqlx::query(
        "CREATE TRIGGER boom BEFORE UPDATE ON quarantine BEGIN SELECT RAISE (ABORT, 'boom'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    assert!(SqliteStore::open(&path).await.is_err());

    let pool = raw(&path).await;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(version, 1);
    for table in TABLES {
        assert_eq!(
            count(&pool, table, "WHERE space LIKE 'default/%'").await,
            0,
            "{table}"
        );
    }
    let guards = count(
        &pool,
        "sqlite_master",
        "WHERE name IN ('events_no_update', 'events_no_delete')",
    )
    .await;
    assert_eq!(guards, 2, "the append-only guards survive a failed move");
    pool.close().await;
}

#[tokio::test]
async fn an_agent_space_is_reachable_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("memory.db"))
        .await
        .unwrap();
    let put = store
        .insert(entry("acme/agents/dev", "the agent learned this"))
        .await
        .unwrap();
    let got = store
        .get(&space("acme/agents/dev"), &put.id)
        .await
        .unwrap()
        .expect("the entry");
    assert_eq!(got.text, "the agent learned this");
    assert!(
        store
            .get(&space("acme/dev"), &put.id)
            .await
            .unwrap()
            .is_none()
    );
}
