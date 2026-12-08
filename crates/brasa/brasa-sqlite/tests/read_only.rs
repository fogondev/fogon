//! `SqliteStore::open_read_only` and `recent_entries`: the person's view of memory never creates,
//! migrates or writes anything.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::collections::BTreeMap;
use std::path::Path;

use brasa_core::application::ports::MemoryStore;
use brasa_core::domain::{
    AgentId, NewEntry, ProfileId, Provenance, SpaceId, TaskId, Tier, Timestamp,
};
use brasa_sqlite::SqliteStore;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

fn entry(profile: &str, tier: Tier, text: &str, at: i64) -> NewEntry {
    NewEntry {
        space: SpaceId::new("default").unwrap(),
        profile: ProfileId::new(profile).unwrap(),
        tier,
        text: text.into(),
        provenance: Provenance {
            agent: Some(AgentId::new("arch").unwrap()),
            task: Some(TaskId::new("FOGO-1").unwrap()),
            tainted: false,
        },
        evidence: Vec::new(),
        supersedes: Vec::new(),
        created_at: Timestamp::from_unix(at),
        valid_until: None,
    }
}

/// Every file next to `path`, with its bytes.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|file| {
            let file = file.unwrap();
            (
                file.file_name().to_string_lossy().into_owned(),
                std::fs::read(file.path()).unwrap(),
            )
        })
        .collect()
}

async fn seeded(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("memory.db");
    let store = SqliteStore::open(&path).await.unwrap();
    store
        .insert(entry("architect", Tier::Semantic, "old\nsecond line", 100))
        .await
        .unwrap();
    store
        .insert(entry("architect", Tier::Semantic, "new", 200))
        .await
        .unwrap();
    store
        .insert(entry("architect", Tier::Working, "note", 300))
        .await
        .unwrap();
    store
        .insert(entry("developer", Tier::Semantic, "other", 400))
        .await
        .unwrap();
    store.close().await;
    path
}

fn scope() -> (SpaceId, ProfileId) {
    (
        SpaceId::new("default").unwrap(),
        ProfileId::new("architect").unwrap(),
    )
}

#[tokio::test]
async fn reads_one_profile_and_tier_newest_first_with_text_cut_and_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = seeded(tmp.path()).await;
    let before = snapshot(tmp.path());
    let (space, profile) = scope();
    let store = SqliteStore::open_read_only(&path).await.unwrap();
    let rows = store
        .recent_entries((&space, &profile), Tier::Semantic, 10, (5, 3))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].text.as_str(), rows[0].created_at), ("new", 200));
    assert_eq!(rows[1].text, "old\ns");
    assert_eq!(rows[0].agent.as_deref(), Some("arc"));
    assert_eq!(rows[0].task.as_deref(), Some("FOG"));
    let limited = store
        .recent_entries((&space, &profile), Tier::Semantic, 1, (50, 50))
        .await
        .unwrap();
    assert_eq!(limited.len(), 1);
    drop(store);
    assert_eq!(snapshot(tmp.path()), before);
}

#[tokio::test]
async fn an_open_writer_with_wal_files_leaves_them_as_they_are() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("memory.db");
    let writer = SqliteStore::open(&path).await.unwrap();
    writer
        .insert(entry("architect", Tier::Semantic, "kept", 1))
        .await
        .unwrap();
    assert!(tmp.path().join("memory.db-wal").exists());
    let wal = std::fs::read(tmp.path().join("memory.db-wal")).unwrap();
    let (space, profile) = scope();
    let reader = SqliteStore::open_read_only(&path).await.unwrap();
    let rows = reader
        .recent_entries((&space, &profile), Tier::Semantic, 10, (50, 50))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    drop(reader);
    assert_eq!(
        std::fs::read(tmp.path().join("memory.db-wal")).unwrap(),
        wal
    );
    drop(writer);
}

#[tokio::test]
async fn refuses_a_missing_file_without_creating_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("memory.db");
    assert!(SqliteStore::open_read_only(&path).await.is_err());
    assert!(!path.exists());
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn refuses_a_database_with_other_migrations_than_this_build_knows() {
    let tmp = tempfile::tempdir().unwrap();
    let path = seeded(tmp.path()).await;
    let mut connection = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    sqlx::query("PRAGMA user_version = 99")
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
    let error = SqliteStore::open_read_only(&path).await.err().unwrap();
    assert!(error.to_string().contains("schema version 99"), "{error}");
}
