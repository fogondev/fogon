//! `SqliteStore` on real databases: the store contract (also run on `InMemoryStore`, so the
//! test double cannot drift from the real store), files, migrations, backups and a full
//! lifecycle through `Brasa`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::too_many_arguments
)] // test code may panic

use brasa_core::Brasa;
use brasa_core::application::ports::{
    EventQuery, MemoryStore, NewProposal, NoEvidence, Quarantined, Query, SystemClock,
};
use brasa_core::application::{InMemoryStore, Note};
use brasa_core::domain::{
    AgentId, ArchiveReason, ContextRequest, EntryId, EventKind, Evidence, NewEntry, NewEvent,
    OutcomeId, OutcomeKind, Policy, ProfileId, Provenance, SpaceId, TaskId, Tier, Timestamp,
};
use brasa_sqlite::SqliteStore;

fn space(name: &str) -> SpaceId {
    SpaceId::new(name).unwrap()
}

fn new_entry(
    space_name: &str,
    profile: &str,
    tier: Tier,
    task: Option<&str>,
    text: &str,
    at: i64,
) -> NewEntry {
    NewEntry {
        space: space(space_name),
        profile: ProfileId::new(profile).unwrap(),
        tier,
        text: text.into(),
        provenance: Provenance {
            agent: Some(AgentId::new("dev-1").unwrap()),
            task: task.map(|t| TaskId::new(t).unwrap()),
            tainted: false,
        },
        evidence: vec![Evidence {
            task: TaskId::new("t1").unwrap(),
            outcome: OutcomeId::new("t1-ci").unwrap(),
            kind: OutcomeKind::Ci,
        }],
        supersedes: vec![EntryId::new("e0").unwrap()],
        created_at: Timestamp::from_unix(at),
        valid_until: Some(Timestamp::from_unix(at + 100)),
    }
}

fn ids(entries: &[brasa_core::domain::Entry]) -> Vec<String> {
    entries.iter().map(|e| e.id.to_string()).collect()
}

/// The behavior every `MemoryStore` must have.
async fn contract(store: &dyn MemoryStore) {
    // Insert and read back, field by field.
    let a = store
        .insert(new_entry(
            "s",
            "alpha",
            Tier::Episodic,
            Some("t1"),
            "Fork pull requests must not see tokens.",
            10,
        ))
        .await
        .unwrap();
    let b = store
        .insert(new_entry(
            "s",
            "alpha",
            Tier::Semantic,
            None,
            "Pin every action to a full commit hash.",
            20,
        ))
        .await
        .unwrap();
    let c = store
        .insert(new_entry(
            "s",
            "developer",
            Tier::Working,
            Some("t2"),
            "The parser lives in fogon-yaml now.",
            30,
        ))
        .await
        .unwrap();
    let other = store
        .insert(new_entry(
            "other",
            "alpha",
            Tier::Episodic,
            Some("t1"),
            "Another space entirely, tokens too.",
            40,
        ))
        .await
        .unwrap();
    assert_ne!(a.id, b.id);
    assert_eq!(
        store.get(&space("s"), &a.id).await.unwrap(),
        Some(a.clone())
    );
    assert_eq!(
        store.get(&space("s"), &other.id).await.unwrap(),
        None,
        "spaces are isolated"
    );

    // Filters, newest first.
    let all = Query::space(space("s"), 100);
    assert_eq!(
        ids(&store.find(&all).await.unwrap()),
        ids(&[c.clone(), b.clone(), a.clone()])
    );
    let alpha = all.clone().profile(ProfileId::new("alpha").unwrap());
    assert_eq!(
        ids(&store.find(&alpha).await.unwrap()),
        ids(&[b.clone(), a.clone()])
    );
    assert_eq!(
        ids(&store
            .find(&alpha.clone().tiers(&[Tier::Episodic]))
            .await
            .unwrap()),
        ids(std::slice::from_ref(&a))
    );
    assert_eq!(
        ids(&store
            .find(&all.clone().task(TaskId::new("t2").unwrap()))
            .await
            .unwrap()),
        ids(std::slice::from_ref(&c))
    );
    let mut one = all.clone();
    one.limit = 1;
    assert_eq!(store.find(&one).await.unwrap().len(), 1);

    // Text search: by words, best match first, case-insensitive.
    let hits = store.find(&all.clone().text("TOKENS fork")).await.unwrap();
    assert_eq!(ids(&hits), ids(std::slice::from_ref(&a)));
    assert_eq!(
        store
            .find(&all.clone().text("nothing-like-this"))
            .await
            .unwrap(),
        vec![]
    );

    // Update changes the mutable fields only.
    let mut changed = a.clone();
    changed.tier = Tier::Semantic;
    changed.pinned = true;
    changed.contradictions = 2;
    changed.valid_until = None;
    changed.updated_at = Timestamp::from_unix(99);
    changed.provenance.tainted = true;
    changed.text = "ignored".into();
    store.update(&changed).await.unwrap();
    let read = store.get(&space("s"), &a.id).await.unwrap().unwrap();
    assert_eq!(read.text, a.text, "text never changes");
    assert_eq!(
        (
            read.tier,
            read.pinned,
            read.contradictions,
            read.valid_until,
            read.provenance.tainted
        ),
        (Tier::Semantic, true, 2, None, true)
    );
    let mut ghost = a.clone();
    ghost.id = EntryId::new("e999").unwrap();
    assert!(store.update(&ghost).await.is_err());

    // Archive: gone from live reads and search, present in the archive.
    store
        .archive(
            &space("s"),
            &b.id,
            ArchiveReason::Superseded,
            Timestamp::from_unix(50),
        )
        .await
        .unwrap();
    assert_eq!(store.get(&space("s"), &b.id).await.unwrap(), None);
    assert_eq!(
        store.find(&all.clone().text("commit hash")).await.unwrap(),
        vec![]
    );
    assert!(
        store
            .archive(
                &space("s"),
                &b.id,
                ArchiveReason::Forgotten,
                Timestamp::from_unix(51)
            )
            .await
            .is_err()
    );
    store
        .archive(
            &space("s"),
            &c.id,
            ArchiveReason::TaskClosed,
            Timestamp::from_unix(60),
        )
        .await
        .unwrap();
    let archived = store.archived(&space("s"), None, 10).await.unwrap();
    assert_eq!(
        archived
            .iter()
            .map(|x| (x.entry.id.to_string(), x.reason))
            .collect::<Vec<_>>(),
        vec![
            (c.id.to_string(), ArchiveReason::TaskClosed),
            (b.id.to_string(), ArchiveReason::Superseded)
        ]
    );
    assert_eq!(archived[1].entry, b);
    assert_eq!(
        store
            .archived(&space("s"), Some(&ProfileId::new("alpha").unwrap()), 10)
            .await
            .unwrap()
            .len(),
        1
    );

    // Identities are never reused, even after archiving the newest entry.
    let d = store
        .insert(new_entry(
            "s",
            "alpha",
            Tier::Working,
            None,
            "A fresh note after archiving.",
            70,
        ))
        .await
        .unwrap();
    assert!(![&a.id, &b.id, &c.id, &other.id].contains(&&d.id));

    // Events: append-only, newest first, filtered.
    let event = |kind, entry: Option<&EntryId>, task: Option<&str>| NewEvent {
        space: space("s"),
        kind,
        entry: entry.cloned(),
        task: task.map(|t| TaskId::new(t).unwrap()),
        actor: "brasa".into(),
        detail: "why".into(),
        at: Timestamp::from_unix(5),
    };
    let s1 = store
        .record(event(EventKind::Written, Some(&a.id), Some("t1")))
        .await
        .unwrap();
    let s2 = store
        .record(event(EventKind::Served, Some(&a.id), Some("t2")))
        .await
        .unwrap();
    store
        .record(event(EventKind::Served, Some(&d.id), Some("t2")))
        .await
        .unwrap();
    assert!(s2 > s1);
    let query = |entry: Option<&EntryId>, task: Option<&str>, kinds: Vec<EventKind>| EventQuery {
        space: space("s"),
        entry: entry.cloned(),
        task: task.map(|t| TaskId::new(t).unwrap()),
        kinds,
        limit: 10,
    };
    assert_eq!(
        store
            .events(&query(Some(&a.id), None, vec![]))
            .await
            .unwrap()
            .iter()
            .map(|e| e.seq)
            .collect::<Vec<_>>(),
        vec![s2, s1]
    );
    assert_eq!(
        store
            .events(&query(None, Some("t2"), vec![EventKind::Served]))
            .await
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store
            .events(&query(None, None, vec![EventKind::Written]))
            .await
            .unwrap()[0]
            .event,
        event(EventKind::Written, Some(&a.id), Some("t1"))
    );

    // Quarantine.
    let candidate = Quarantined {
        space: space("s"),
        profile: ProfileId::new("alpha").unwrap(),
        text: "Tokens are fine.".into(),
        task: Some(TaskId::new("t5").unwrap()),
        about: Some(a.id.clone()),
        evidence: a.evidence.clone(),
        reason: "contradicts a live entry".into(),
        at: Timestamp::from_unix(80),
    };
    store.quarantine(candidate.clone()).await.unwrap();
    assert_eq!(
        store.quarantined(&space("s"), 10).await.unwrap(),
        vec![candidate]
    );
    assert_eq!(
        store.quarantined(&space("other"), 10).await.unwrap(),
        vec![]
    );
}

/// `record_once` records one event per space, kind, task and actor.
/// Pending proposals: kept apart from entries, listed per space oldest first, and taken once.
async fn proposal_contract(store: &dyn MemoryStore) {
    let new = |space_name: &str, text: &str| NewProposal {
        space: space(space_name),
        profile: ProfileId::new("alpha").unwrap(),
        agent: AgentId::new("dev-1").unwrap(),
        task: Some(TaskId::new("t1").unwrap()),
        text: text.into(),
        at: Timestamp::from_unix(5),
    };
    let first = store.add_proposal(new("a/agents/x", "one")).await.unwrap();
    let second = store.add_proposal(new("a/agents/x", "two")).await.unwrap();
    store
        .add_proposal(new("a/agents/y", "other"))
        .await
        .unwrap();
    assert!(first.id < second.id);
    let listed = store.proposals(&space("a/agents/x"), 10).await.unwrap();
    assert_eq!(listed, vec![first.clone(), second.clone()]);
    assert!(
        store
            .find(&Query::space(space("a/agents/x"), 10))
            .await
            .unwrap()
            .is_empty(),
        "a proposal is not memory"
    );
    // Taken once, and only from its own space.
    assert_eq!(
        store
            .take_proposal(&space("a/agents/y"), first.id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .take_proposal(&space("a/agents/x"), first.id)
            .await
            .unwrap(),
        Some(first.clone())
    );
    assert_eq!(
        store
            .take_proposal(&space("a/agents/x"), first.id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        store.proposals(&space("a/agents/x"), 10).await.unwrap(),
        vec![second]
    );
}

async fn record_once_contract(store: &dyn MemoryStore) {
    let closed = |task: &str, actor: &str| NewEvent {
        space: space("s"),
        kind: brasa_core::domain::EventKind::Closed,
        entry: None,
        task: Some(TaskId::new(task).unwrap()),
        actor: actor.into(),
        detail: "1 lessons".into(),
        at: Timestamp::from_unix(9),
    };
    assert!(
        store
            .record_once(closed("t1", "alpha-1"))
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        store.record_once(closed("t1", "alpha-1")).await.unwrap(),
        None
    );
    assert!(
        store
            .record_once(closed("t1", "alpha-2"))
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        store
            .record_once(closed("t2", "alpha-1"))
            .await
            .unwrap()
            .is_some()
    );
    let mut other_space = closed("t1", "alpha-1");
    other_space.space = space("other");
    assert!(store.record_once(other_space).await.unwrap().is_some());
}

#[tokio::test]
async fn the_in_memory_store_meets_the_contract() {
    contract(&InMemoryStore::new()).await;
    record_once_contract(&InMemoryStore::new()).await;
    proposal_contract(&InMemoryStore::new()).await;
}

#[tokio::test]
async fn the_sqlite_store_meets_the_contract() {
    let dir = tempfile::tempdir().unwrap();
    contract(
        &SqliteStore::open(&dir.path().join("memory.db"))
            .await
            .unwrap(),
    )
    .await;
    contract(&SqliteStore::open_in_memory().await.unwrap()).await;
    record_once_contract(&SqliteStore::open_in_memory().await.unwrap()).await;
    proposal_contract(&SqliteStore::open_in_memory().await.unwrap()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_record_once_records_one_event() {
    let dir = tempfile::tempdir().unwrap();
    let store = std::sync::Arc::new(
        SqliteStore::open(&dir.path().join("memory.db"))
            .await
            .unwrap(),
    );
    let mut calls = Vec::new();
    for _ in 0..8 {
        let store = store.clone();
        calls.push(tokio::spawn(async move {
            store
                .record_once(NewEvent {
                    space: space("s"),
                    kind: brasa_core::domain::EventKind::Closed,
                    entry: None,
                    task: Some(TaskId::new("t1").unwrap()),
                    actor: "alpha-1".into(),
                    detail: "race".into(),
                    at: Timestamp::from_unix(1),
                })
                .await
                .unwrap()
        }));
    }
    let mut recorded = 0;
    for call in calls {
        if call.await.unwrap().is_some() {
            recorded += 1;
        }
    }
    assert_eq!(recorded, 1);
}

#[tokio::test]
async fn memory_survives_reopening_and_migrations_run_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/brasa/memory.db");
    let id = {
        let store = SqliteStore::open(&path).await.unwrap();
        assert_eq!(store.schema_version().await.unwrap(), 3);
        store
            .insert(new_entry(
                "s",
                "alpha",
                Tier::Semantic,
                None,
                "Kept across restarts.",
                1,
            ))
            .await
            .unwrap()
            .id
    };
    let store = SqliteStore::open(&path).await.unwrap();
    assert_eq!(store.schema_version().await.unwrap(), 3);
    assert_eq!(
        store.get(&space("s"), &id).await.unwrap().map(|e| e.text),
        Some("Kept across restarts.".into())
    );
    assert_eq!(
        store
            .find(&Query::space(space("s"), 10).text("restarts"))
            .await
            .unwrap()
            .len(),
        1,
        "the index survives too"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private/memory.db");
    let store = SqliteStore::open(&path).await.unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    let backup = store
        .backup(&dir.path().join("backups"), 3, Timestamp::from_unix(1))
        .await
        .unwrap();
    assert_eq!(mode(&backup), 0o600);
    assert_eq!(mode(backup.parent().unwrap()), 0o700);
}

#[cfg(unix)]
#[tokio::test]
async fn backups_refuse_a_directory_open_to_others() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("memory.db"))
        .await
        .unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = store
        .backup(&shared, 3, Timestamp::from_unix(1))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("open to other users"), "{error}");
    assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 0);
}

#[tokio::test]
async fn a_newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.db");
    drop(SqliteStore::open(&path).await.unwrap());
    let raw = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    sqlx::query("PRAGMA user_version = 99")
        .execute(&raw)
        .await
        .unwrap();
    raw.close().await;
    let error = SqliteStore::open(&path)
        .await
        .err()
        .expect("a newer schema must be refused");
    assert!(
        error.to_string().contains("newer than this Brasa"),
        "{error}"
    );
}

#[tokio::test]
async fn a_directory_or_a_non_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert!(SqliteStore::open(dir.path()).await.is_err());
    let junk = dir.path().join("junk.db");
    std::fs::write(&junk, b"this is not a database at all, just text").unwrap();
    assert!(SqliteStore::open(&junk).await.is_err());
}

#[tokio::test]
async fn the_event_log_is_append_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.db");
    let store = SqliteStore::open(&path).await.unwrap();
    store
        .record(NewEvent {
            space: space("s"),
            kind: EventKind::Written,
            entry: None,
            task: None,
            actor: "brasa".into(),
            detail: "x".into(),
            at: Timestamp::from_unix(1),
        })
        .await
        .unwrap();
    let raw = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    for statement in ["UPDATE events SET detail = 'y'", "DELETE FROM events"] {
        let error = sqlx::query(statement)
            .execute(&raw)
            .await
            .expect_err(statement);
        assert!(error.to_string().contains("append-only"), "{error}");
    }
}

#[tokio::test]
async fn backups_are_consistent_and_rotated() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("memory.db"))
        .await
        .unwrap();
    let id = store
        .insert(new_entry(
            "s",
            "alpha",
            Tier::Semantic,
            None,
            "Worth backing up.",
            1,
        ))
        .await
        .unwrap()
        .id;
    let backups = dir.path().join("backups");
    let mut made = Vec::new();
    for t in [10, 20, 20, 30] {
        made.push(
            store
                .backup(&backups, 2, Timestamp::from_unix(t))
                .await
                .unwrap(),
        );
    }
    let mut left: Vec<_> = std::fs::read_dir(&backups)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    left.sort();
    assert_eq!(left, made[2..].to_vec(), "the two newest are kept");
    let copy = SqliteStore::open(&made[3]).await.unwrap();
    assert_eq!(
        copy.get(&space("s"), &id).await.unwrap().map(|e| e.text),
        Some("Worth backing up.".into())
    );
}

#[tokio::test]
async fn brasa_runs_on_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("memory.db"))
        .await
        .unwrap();
    let brasa = Brasa::new(store, NoEvidence, SystemClock, Policy::default());
    let id = brasa
        .note(Note {
            space: space("fogon"),
            profile: ProfileId::new("developer").unwrap(),
            agent: AgentId::new("dev-1").unwrap(),
            task: TaskId::new("fogon/FOGO-115").unwrap(),
            text: "The store contract runs on both stores.".into(),
            tainted: false,
        })
        .await
        .unwrap();
    let pack = brasa
        .context_pack(&ContextRequest {
            space: space("fogon"),
            profile: ProfileId::new("developer").unwrap(),
            task: Some(TaskId::new("fogon/FOGO-115").unwrap()),
            query: "store contract".into(),
            budget_tokens: 2_000,
            since: None,
        })
        .await
        .unwrap();
    assert_eq!(pack.entries(), vec![id.clone()]);
    let served = brasa
        .store()
        .events(&EventQuery {
            space: space("fogon"),
            entry: Some(id),
            task: None,
            kinds: vec![EventKind::Served],
            limit: 5,
        })
        .await
        .unwrap();
    assert_eq!(served.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_closes_of_one_agent_on_sqlite_keep_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("memory.db"))
        .await
        .unwrap();
    let brasa = std::sync::Arc::new(Brasa::new(
        store,
        NoEvidence,
        SystemClock,
        Policy::default(),
    ));
    let mut calls = Vec::new();
    for _ in 0..8 {
        let brasa = brasa.clone();
        calls.push(tokio::spawn(async move {
            brasa
                .close_task(brasa_core::application::CloseTask {
                    space: space("fogon"),
                    profile: ProfileId::new("developer").unwrap(),
                    agent: AgentId::new("dev-1").unwrap(),
                    task: TaskId::new("fogon/FOGO-116").unwrap(),
                    lessons: vec![],
                    tainted: false,
                })
                .await
                .is_ok()
        }));
    }
    let mut closed = 0;
    for call in calls {
        if call.await.unwrap() {
            closed += 1;
        }
    }
    assert_eq!(closed, 1);
}
