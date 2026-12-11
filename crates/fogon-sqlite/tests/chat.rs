//! The skills loaded in the tasks of a chat (migration 19).

#![allow(clippy::expect_used)] // a test helper may panic

use fogon_core::factory::domain::{RemoteId, StateScope};
use fogon_core::perspective::application::SkillStore;
use fogon_core::perspective::domain::NewSkillLoad;
use fogon_sqlite::SqliteStateStore;

fn scope(name: &str) -> StateScope {
    StateScope::new(name).expect("scope")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("id")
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
