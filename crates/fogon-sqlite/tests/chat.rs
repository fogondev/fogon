//! The chat sessions fogond remembers (migration 6).

#![allow(clippy::expect_used)] // a test helper may panic

use fogon_core::chat::application::{ChatSessionStore, StoredSession};
use fogon_core::factory::domain::{RemoteId, StateScope};
use fogon_sqlite::SqliteStateStore;

fn scope(name: &str) -> StateScope {
    StateScope::new(name).expect("scope")
}

fn session(project: &str, id: &str, created: i64) -> StoredSession {
    StoredSession {
        project: project.to_owned(),
        session: RemoteId::new(id).expect("id"),
        cos_agent: RemoteId::new("agent-1").expect("id"),
        created_at: created,
    }
}

#[tokio::test]
async fn a_session_is_stored_replaced_and_read_back_by_scope() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let store = SqliteStateStore::open(&path).await.expect("open");
    assert_eq!(store.chat_sessions(&scope("a")).await.expect("read"), []);

    store
        .put_chat_session(&scope("a"), &session("p1", "s1", 10))
        .await
        .expect("put");
    store
        .put_chat_session(&scope("a"), &session("p2", "s2", 20))
        .await
        .expect("put");
    store
        .put_chat_session(&scope("b"), &session("p1", "other", 30))
        .await
        .expect("put");
    // The same project again replaces its row.
    store
        .put_chat_session(&scope("a"), &session("p1", "s3", 40))
        .await
        .expect("replace");

    let mut rows = store.chat_sessions(&scope("a")).await.expect("read");
    rows.sort_by(|x, y| x.project.cmp(&y.project));
    assert_eq!(rows, vec![session("p1", "s3", 40), session("p2", "s2", 20)]);
    assert_eq!(
        store.chat_sessions(&scope("b")).await.expect("read").len(),
        1
    );

    // It survives a reopen.
    drop(store);
    let again = SqliteStateStore::open(&path).await.expect("reopen");
    assert_eq!(
        again.chat_sessions(&scope("a")).await.expect("read").len(),
        2
    );
}
