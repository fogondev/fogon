//! The chats fogond remembers (migrations 7 and 19) and the skills loaded in them.

#![allow(clippy::expect_used)] // a test helper may panic

use fogon_core::chat::application::{ChatSessionStore, StoredSession};
use fogon_core::factory::domain::{RemoteId, StateScope};
use fogon_core::perspective::application::SkillStore;
use fogon_core::perspective::domain::NewSkillLoad;
use fogon_sqlite::SqliteStateStore;
use sqlx::Connection;

fn scope(name: &str) -> StateScope {
    StateScope::new(name).expect("scope")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("id")
}

fn session(project: &str, id: &str, created: i64) -> StoredSession {
    StoredSession {
        project: project.to_owned(),
        session: RemoteId::new(id).expect("id"),
        agent: RemoteId::new("agent-1").expect("id"),
        created_at: created,
    }
}

fn load(project: &str, task: &str, skill: &str, at: i64) -> NewSkillLoad {
    NewSkillLoad {
        project: project.to_owned(),
        task: task.to_owned(),
        skill: skill.to_owned(),
        at,
    }
}

#[tokio::test]
async fn a_project_keeps_every_chat_it_opened_and_each_scope_its_own() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let store = SqliteStateStore::open(&path).await.expect("open");
    assert_eq!(store.chat_sessions(&scope("a")).await.expect("read"), []);

    for (scope_name, chat) in [
        ("a", session("p1", "s1", 10)),
        ("a", session("p2", "s2", 20)),
        ("b", session("p1", "other", 30)),
        // A second chat of the same project: it does not replace the first.
        ("a", session("p1", "s3", 40)),
    ] {
        store
            .put_chat_session(&scope(scope_name), &chat)
            .await
            .expect("put");
    }
    // Storing a session again changes nothing.
    store
        .put_chat_session(&scope("a"), &session("p1", "s1", 999))
        .await
        .expect("again");

    let rows = store.chat_sessions(&scope("a")).await.expect("read");
    assert_eq!(
        rows,
        vec![
            session("p1", "s1", 10),
            session("p1", "s3", 40),
            session("p2", "s2", 20)
        ]
    );
    assert_eq!(
        store.chat_sessions(&scope("b")).await.expect("read").len(),
        1
    );

    // It survives a reopen.
    drop(store);
    let again = SqliteStateStore::open(&path).await.expect("reopen");
    assert_eq!(
        again.chat_sessions(&scope("a")).await.expect("read").len(),
        3
    );
}

#[tokio::test]
async fn the_chat_a_project_had_before_migration_19_is_still_its_chat() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    drop(SqliteStateStore::open(&path).await.expect("open"));
    // Put the database back where build 18 left it: one row in the old table, no `chats` row.
    let mut conn = sqlx::SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .expect("raw");
    for sql in [
        "DROP TABLE chats",
        "DROP TABLE chat_tasks",
        "DROP TABLE skill_loads",
        "DROP TABLE work_run_events",
        "DROP TABLE auth_tokens",
        "DROP TABLE orch_runtimes",
        "DROP TABLE work_runs",
        "DROP TABLE work_messages",
        "DROP TABLE work_tickets",
        "DROP TABLE work_projects",
        "DELETE FROM schema_migrations WHERE version >= 19",
        "INSERT INTO chat_sessions (scope, project, remote_session_id, cos_agent_id, created_at) \
         VALUES ('a', 'p1', 'old', 'agent-0', 5)",
    ] {
        sqlx::query(sql).execute(&mut conn).await.expect("sql");
    }
    drop(conn);
    let store = SqliteStateStore::open(&path).await.expect("reopen");
    let mut old = session("p1", "old", 5);
    old.agent = id("agent-0");
    assert_eq!(
        store.chat_sessions(&scope("a")).await.expect("read"),
        vec![old]
    );
}

#[tokio::test]
async fn a_skill_loaded_in_a_task_of_a_chat_is_a_skill_of_that_chat() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = SqliteStateStore::open(&dir.path().join("state.db"))
        .await
        .expect("open");
    let (a, b) = (scope("a"), id("s1"));
    assert_eq!(
        store.chat_skills(&a, &b).await.expect("read"),
        Vec::<String>::new()
    );

    // The hook (another process) records loads by task; fogond ties tasks to chats.
    store
        .record_skill_load(&load("p1", "t1", "security", 100))
        .await
        .expect("load");
    store
        .record_skill_load(&load("p1", "t2", "architecture", 50))
        .await
        .expect("load");
    store
        .record_skill_load(&load("p1", "t3", "qa", 10))
        .await
        .expect("load");
    store.bind_chat_task(&a, &b, &id("t1")).await.expect("bind");
    store.bind_chat_task(&a, &b, &id("t2")).await.expect("bind");
    store
        .bind_chat_task(&a, &id("s2"), &id("t3"))
        .await
        .expect("bind");
    // Binding again, and loading again, change nothing.
    store
        .bind_chat_task(&a, &b, &id("t1"))
        .await
        .expect("again");
    store
        .record_skill_load(&load("p1", "t1", "security", 200))
        .await
        .expect("again");

    assert_eq!(
        store.chat_skills(&a, &b).await.expect("read"),
        vec!["architecture".to_owned(), "security".to_owned()]
    );
    assert_eq!(
        store.chat_skills(&a, &id("s2")).await.expect("read"),
        vec!["qa".to_owned()]
    );
    // Another scope has not bound those tasks.
    assert_eq!(
        store.chat_skills(&scope("b"), &b).await.expect("read"),
        Vec::<String>::new()
    );
}
