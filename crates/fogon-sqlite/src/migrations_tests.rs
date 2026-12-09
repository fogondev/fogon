//! Migration runner and dialect-independence tests. Each test uses its own database file.

use std::path::{Path, PathBuf};

use fogon_core::factory::application::StateError;
use sea_query::{PostgresQueryBuilder, SqliteQueryBuilder, Table};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, Row, SqliteConnection};

use crate::migrations::{
    Migration, SchemaStatement, create_table, migrations, record_applied,
    schema_migrations_statements, select_applied,
};
use crate::store::SqliteStateStore;

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("state.db")
}

async fn raw(path: &Path) -> SqliteConnection {
    SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .expect("raw connection")
}

fn extra_table(name: &'static str) -> SchemaStatement {
    create_table(
        Table::create()
            .table(sea_query::Alias::new(name))
            .col(sea_query::ColumnDef::new(sea_query::Alias::new("id")).text())
            .take(),
    )
}

fn m1() -> Migration {
    migrations().remove(0)
}

fn m2() -> Migration {
    Migration {
        version: 2,
        name: "extra",
        statements: vec![extra_table("extra")],
    }
}

async fn versions(path: &Path) -> Vec<(i64, String)> {
    let mut conn = raw(path).await;
    sqlx::query("SELECT version, name FROM schema_migrations ORDER BY version")
        .fetch_all(&mut conn)
        .await
        .expect("select")
        .iter()
        .map(|r| (r.get::<i64, _>(0), r.get::<String, _>(1)))
        .collect()
}

#[tokio::test]
async fn ac3_only_missing_migrations_are_applied() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    SqliteStateStore::open_with(&path, &[m1()])
        .await
        .expect("open v1");
    let mut conn = raw(&path).await;
    let applied_at: i64 = sqlx::query("SELECT applied_at FROM schema_migrations WHERE version = 1")
        .fetch_one(&mut conn)
        .await
        .expect("row")
        .get(0);
    drop(conn);

    SqliteStateStore::open_with(&path, &[m1(), m2()])
        .await
        .expect("open v2");
    assert_eq!(
        versions(&path).await,
        vec![(1, "create_state_tables".into()), (2, "extra".into())]
    );
    let mut conn = raw(&path).await;
    let again: i64 = sqlx::query("SELECT applied_at FROM schema_migrations WHERE version = 1")
        .fetch_one(&mut conn)
        .await
        .expect("row")
        .get(0);
    assert_eq!(again, applied_at, "migration 1 must not run again");
}

#[tokio::test]
async fn ac22_migration_2_applies_on_a_version_1_database_and_keeps_its_rows() {
    use fogon_core::factory::application::StateStore;
    use fogon_core::factory::domain::{
        NewAgent, NewProject, NewRuntime, NewWorkflow, Provider, RemoteId, Role, RuntimeKind,
        StateScope,
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let scope = StateScope::new("s").expect("scope");
    let remote = |v: &str| RemoteId::new(v).expect("remote");
    let name = |v: &str| v.parse().expect("name");
    {
        let v1 = SqliteStateStore::open_with(&path, &[m1()])
            .await
            .expect("open v1");
        let runtime = v1
            .insert_runtime(
                &scope,
                NewRuntime {
                    name: name("local"),
                    kind: RuntimeKind::Host,
                    remote_id: remote("d1"),
                },
            )
            .await
            .expect("runtime");
        v1.insert_agent(
            &scope,
            NewAgent {
                name: name("dev"),
                role: Role::Developer,
                provider: Provider::ClaudeCode,
                runtime: runtime.id,
                remote_id: remote("a1"),
            },
        )
        .await
        .expect("agent");
        v1.insert_project(
            &scope,
            NewProject {
                name: name("fogon"),
                home_repo: "https://github.com/fogondev/fogon".into(),
                team: vec![],
                remote_id: remote("p1"),
            },
        )
        .await
        .expect("project");
    }
    let v2 = SqliteStateStore::open(&path).await.expect("open v2");
    assert_eq!(
        versions(&path).await,
        vec![
            (1, "create_state_tables".into()),
            (2, "add_sync_tables".into()),
            (3, "add_usage_tables".into()),
            (4, "add_status_change_tables".into()),
            (5, "add_issue_title_columns".into()),
            (6, "add_activity_indexes".into()),
            (7, "add_chat_sessions".into()),
            (8, "add_routing_tables".into()),
            (9, "add_routing_runs".into())
        ]
    );
    assert_eq!(v2.agents(&scope).await.expect("agents").len(), 1);
    assert_eq!(v2.runtimes(&scope).await.expect("runtimes").len(), 1);
    let project = v2
        .project(&scope, &name("fogon"))
        .await
        .expect("project")
        .expect("kept");
    v2.insert_workflow(
        &scope,
        NewWorkflow {
            project: project.id,
            remote_id: remote("w1"),
        },
    )
    .await
    .expect("the new tables work");
}

#[tokio::test]
async fn ac4_a_newer_schema_fails_and_leaves_the_file_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let store = SqliteStateStore::open(&path).await.expect("open");
    drop(store);
    let mut conn = raw(&path).await;
    sqlx::query(
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (10, 'future', 0)",
    )
    .execute(&mut conn)
    .await
    .expect("insert");
    conn.close().await.expect("close");
    let before = std::fs::read(&path).expect("read");

    let error = SqliteStateStore::open(&path).await.expect_err("newer");
    assert_eq!(
        error,
        StateError::NewerSchema {
            found: 10,
            supported: 9
        }
    );
    assert!(error.to_string().contains("upgrade Fogón"));
    assert_eq!(std::fs::read(&path).expect("read"), before);
}

#[tokio::test]
async fn ac5_a_renamed_version_or_a_gap_is_a_mismatch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let renamed = Migration {
        name: "other_name",
        ..m1()
    };
    SqliteStateStore::open_with(&path, &[renamed])
        .await
        .expect("open");
    let error = SqliteStateStore::open(&path).await.expect_err("renamed");
    assert_eq!(error, StateError::SchemaMismatch { version: 1 });

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    SqliteStateStore::open_with(&path, &[m1()])
        .await
        .expect("open");
    let mut conn = raw(&path).await;
    sqlx::query("INSERT INTO schema_migrations (version, name, applied_at) VALUES (3, 'm3', 0)")
        .execute(&mut conn)
        .await
        .expect("insert");
    drop(conn);
    let m3 = Migration {
        version: 3,
        name: "m3",
        statements: vec![],
    };
    let error = SqliteStateStore::open_with(&path, &[m1(), m2(), m3])
        .await
        .expect_err("gap");
    assert_eq!(error, StateError::SchemaMismatch { version: 3 });
}

#[tokio::test]
async fn ac6_a_failing_migration_leaves_no_trace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let broken = Migration {
        version: 2,
        name: "broken",
        // The second statement fails: the table already exists.
        statements: vec![extra_table("half"), extra_table("half")],
    };
    let error = SqliteStateStore::open_with(&path, &[m1(), broken])
        .await
        .expect_err("broken");
    assert!(matches!(&error, StateError::Unavailable(m) if m.contains("migration 2")));
    assert_eq!(
        versions(&path).await,
        vec![(1, "create_state_tables".into())]
    );
    let mut conn = raw(&path).await;
    let tables = sqlx::query("SELECT name FROM sqlite_master WHERE name = 'half'")
        .fetch_all(&mut conn)
        .await
        .expect("select");
    assert!(
        tables.is_empty(),
        "the half-applied table must be rolled back"
    );
}

#[test]
fn ac16_every_migration_renders_for_sqlite_and_postgres() {
    let mut rendered = 0;
    for migration in migrations() {
        for statement in &migration.statements {
            let sqlite = statement.render(SqliteQueryBuilder);
            let postgres = statement.render(PostgresQueryBuilder);
            assert!(!sqlite.is_empty() && !postgres.is_empty());
            let upper = postgres.to_uppercase();
            for banned in ["AUTOINCREMENT", "ROWID", "PRAGMA"] {
                assert!(!upper.contains(banned), "{banned} in {postgres}");
            }
            rendered += 1;
        }
    }
    assert!(rendered > 0);

    for statement in schema_migrations_statements() {
        assert_ne!(statement.render(PostgresQueryBuilder), "");
        assert_ne!(statement.render(SqliteQueryBuilder), "");
    }
    let (select, _) = select_applied().build(PostgresQueryBuilder);
    assert!(select.contains("schema_migrations"));
    let (insert, values) = record_applied(&m1(), 7).build(PostgresQueryBuilder);
    assert!(insert.contains("INSERT INTO"));
    assert_eq!(values.0.len(), 3);
}
