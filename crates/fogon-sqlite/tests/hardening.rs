//! Hardening tests of the SQLite state store (FOGO-21: CISO findings S1 to S3 of FOGO-19), through
//! `SqliteStateStore::open` and the `StateStore` port. Each test uses its own database file.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use fogon_core::factory::application::{StateError, StateStore};
use fogon_core::factory::domain::{
    ChangeAction, EntityKind, NewAgent, NewProject, NewRuntime, NewSyncRun, Provider, RemoteId,
    RuntimeKind, StateScope, SyncChange, SyncOutcome, Timestamp,
};
use fogon_core::shared::domain::Name;
use fogon_sqlite::SqliteStateStore;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, SqliteConnection};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("state.db")
}

async fn raw(path: &Path) -> Result<SqliteConnection, sqlx::Error> {
    SqliteConnectOptions::new().filename(path).connect().await
}

/// Runs statements on a raw connection and closes it, so the file is complete on disk.
async fn plant(path: &Path, statements: &[&str]) -> TestResult {
    let mut conn = raw(path).await?;
    for statement in statements {
        sqlx::query(sqlx::AssertSqlSafe(*statement))
            .execute(&mut conn)
            .await?;
    }
    // The dropped store may still hold pooled connections, so closing this one would not fold the WAL.
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    Ok(())
}

async fn table_exists(path: &Path, table: &str) -> Result<bool, sqlx::Error> {
    let mut conn = raw(path).await?;
    let rows = sqlx::query("SELECT name FROM sqlite_master WHERE name = ?")
        .bind(table)
        .fetch_all(&mut conn)
        .await?;
    Ok(!rows.is_empty())
}

fn message(error: &StateError) -> String {
    match error {
        StateError::Unavailable(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Asserts that `open` refuses the file with `phrase` and leaves it byte for byte unchanged.
async fn assert_refused(path: &Path, phrase: &str) -> TestResult {
    let before = std::fs::read(path)?;
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let had_wal = wal.exists();
    let error = SqliteStateStore::open(path)
        .await
        .err()
        .ok_or("open must be refused")?;
    assert!(
        matches!(&error, StateError::Unavailable(text) if text.contains(phrase)),
        "unexpected error: {error:?}"
    );
    assert_eq!(std::fs::read(path)?, before, "the file must not change");
    // A read-only connection to a file in WAL mode may create an empty `-wal`; it must hold nothing.
    if !had_wal && wal.exists() {
        assert_eq!(std::fs::metadata(&wal)?.len(), 0, "nothing may be logged");
    }
    Ok(())
}

async fn fogon_file(path: &Path) -> TestResult {
    let store = SqliteStateStore::open(path).await?;
    drop(store);
    // Close the WAL so the main file holds everything and raw connections see a plain file.
    let mut conn = raw(path).await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    Ok(())
}

const PLANTED_TRIGGER: &str =
    "CREATE TRIGGER planted AFTER INSERT ON runtimes BEGIN DELETE FROM projects; END";

#[tokio::test]
async fn ac2_a_planted_trigger_is_refused_and_the_file_unchanged() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = db_path(&dir);
    fogon_file(&path).await?;
    plant(&path, &[PLANTED_TRIGGER]).await?;
    assert_refused(&path, "did not create").await
}

#[tokio::test]
async fn ac3_a_planted_view_is_refused_and_the_file_unchanged() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = db_path(&dir);
    fogon_file(&path).await?;
    plant(&path, &["CREATE VIEW planted AS SELECT 1"]).await?;
    assert_refused(&path, "did not create").await
}

const SQLITE_NAMED_TRIGGER: &str = "INSERT INTO sqlite_schema (type, name, tbl_name, rootpage, sql) VALUES ('trigger', 'sqlite_planted', 'runtimes', 0, 'CREATE TRIGGER sqlite_planted AFTER INSERT ON runtimes BEGIN DELETE FROM projects; END')";
const UPPER_TRIGGER: &str = "INSERT INTO sqlite_schema (type, name, tbl_name, rootpage, sql) VALUES ('TRIGGER', 'planted', 'runtimes', 0, 'CREATE TRIGGER planted AFTER INSERT ON runtimes BEGIN DELETE FROM projects; END')";

async fn plant_hidden(path: &Path, row: &str) -> TestResult {
    let mut conn = raw(path).await?;
    sqlx::query("PRAGMA writable_schema = ON")
        .execute(&mut conn)
        .await?;
    sqlx::query(sqlx::AssertSqlSafe(row))
        .execute(&mut conn)
        .await?;
    sqlx::query("PRAGMA writable_schema = OFF")
        .execute(&mut conn)
        .await?;
    // The dropped store may still hold pooled connections, so closing this one would not fold the WAL.
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    Ok(())
}

/// Proves on a copy that SQLite loads the planted trigger and runs it on a write.
async fn assert_trigger_is_live(path: &Path) -> TestResult {
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("copy.db");
    std::fs::copy(path, &copy)?;
    let mut conn = raw(&copy).await?;
    sqlx::query("INSERT INTO projects (id, scope, name, home_repo, remote_id) VALUES ('p', 's', 'p', 'r', 'r')")
        .execute(&mut conn)
        .await?;
    sqlx::query("INSERT INTO runtimes (id, scope, name, kind, remote_id) VALUES ('r', 's', 'r', 'host', 'r')")
        .execute(&mut conn)
        .await?;
    let left = sqlx::query("SELECT id FROM projects")
        .fetch_all(&mut conn)
        .await?;
    assert!(left.is_empty(), "the planted trigger must be live");
    Ok(())
}

#[tokio::test]
async fn ac4_a_trigger_named_like_an_internal_object_is_refused() -> TestResult {
    for row in [SQLITE_NAMED_TRIGGER, UPPER_TRIGGER] {
        let dir = tempfile::tempdir()?;
        let path = db_path(&dir);
        fogon_file(&path).await?;
        plant_hidden(&path, row).await?;
        assert_trigger_is_live(&path).await?;
        assert_refused(&path, "did not create").await?;
    }
    Ok(())
}

#[tokio::test]
async fn ac6_another_applications_database_is_refused_and_unchanged() -> TestResult {
    let cases: [(&str, &[&str]); 5] = [
        (
            "a",
            &[
                "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)",
                "INSERT INTO notes (body) VALUES ('hello')",
            ],
        ),
        ("b", &["CREATE VIEW v AS SELECT 1"]),
        (
            "c",
            &[
                "CREATE TABLE schema_migrations (version TEXT PRIMARY KEY)",
                "INSERT INTO schema_migrations (version) VALUES ('20240101000000')",
                "CREATE TABLE ar_internal_metadata (key TEXT PRIMARY KEY, value TEXT)",
                "CREATE TABLE users (id INTEGER PRIMARY KEY)",
            ],
        ),
        (
            "d",
            &["CREATE TABLE schema_migrations (version TEXT PRIMARY KEY)"],
        ),
        (
            "e",
            &[
                "CREATE TABLE schema_migrations (version INTEGER, name TEXT, applied_at INTEGER)",
                "CREATE TABLE users (id INTEGER PRIMARY KEY)",
            ],
        ),
    ];
    for (case, statements) in cases {
        let dir = tempfile::tempdir()?;
        let path = db_path(&dir);
        std::fs::File::create(&path)?;
        plant(&path, statements).await?;
        assert_refused(&path, "not a Fogón state database")
            .await
            .map_err(|e| format!("case {case}: {e}"))?;
        assert!(
            !table_exists(&path, "runtimes").await?,
            "case {case}: no Fogón table may be added"
        );
    }
    Ok(())
}

#[tokio::test]
async fn ac7_an_empty_database_is_migrated() -> TestResult {
    // (a) the 0-byte file that `open` creates; (b) a valid SQLite file with no objects.
    for with_header in [false, true] {
        let dir = tempfile::tempdir()?;
        let path = db_path(&dir);
        if with_header {
            std::fs::File::create(&path)?;
            plant(&path, &["PRAGMA user_version = 1"]).await?;
            assert!(!table_exists(&path, "runtimes").await?);
        }
        let store = SqliteStateStore::open(&path).await?;
        let scope = StateScope::new("s")?;
        store
            .insert_runtime(
                &scope,
                NewRuntime {
                    name: Name::from_str("host")?,
                    kind: RuntimeKind::Host,
                    remote_id: RemoteId::new("rt")?,
                },
            )
            .await?;
    }
    Ok(())
}

#[tokio::test]
async fn ac8_a_newer_fogon_file_with_an_unknown_table_is_newer_schema() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = db_path(&dir);
    fogon_file(&path).await?;
    plant(
        &path,
        &[
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (18, 'future', 0)",
            "CREATE TABLE future_things (id TEXT)",
        ],
    )
    .await?;
    let before = std::fs::read(&path)?;
    let error = SqliteStateStore::open(&path)
        .await
        .err()
        .ok_or("must be refused")?;
    assert_eq!(
        error,
        StateError::NewerSchema {
            found: 18,
            supported: 17
        }
    );
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[tokio::test]
async fn refusal_messages_never_echo_names_or_sql_from_the_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = db_path(&dir);
    fogon_file(&path).await?;
    plant(&path, &["CREATE VIEW secret_view_name AS SELECT 1"]).await?;
    let error = SqliteStateStore::open(&path)
        .await
        .err()
        .ok_or("must be refused")?;
    assert!(!message(&error).contains("secret_view_name"));
    Ok(())
}

const VALUES: [&str; 7] = [
    "'",
    "\"",
    ";",
    "--",
    "%",
    "_",
    "x' OR '1'='1\"; DROP TABLE runtimes; -- %_",
];

#[tokio::test]
async fn ac9_metacharacters_round_trip_exactly() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = SqliteStateStore::open(&db_path(&dir)).await?;
    for (index, value) in VALUES.iter().enumerate() {
        let scope = StateScope::new(format!("scope-{value}"))?;
        let n = format!("n{index}");
        let runtime = store
            .insert_runtime(
                &scope,
                NewRuntime {
                    name: Name::from_str(&n)?,
                    kind: RuntimeKind::Host,
                    remote_id: RemoteId::new(format!("rt-{value}"))?,
                },
            )
            .await?;
        let agent = store
            .insert_agent(
                &scope,
                NewAgent {
                    name: Name::from_str(&n)?,
                    project: None,
                    provider: Provider::ClaudeCode,
                    runtime: runtime.id.clone(),
                    remote_id: RemoteId::new(format!("ag-{value}"))?,
                },
            )
            .await?;
        let project = store
            .insert_project(
                &scope,
                NewProject {
                    name: Name::from_str(&n)?,
                    home_repo: format!("https://example.com/{value}"),
                    remote_id: RemoteId::new(format!("pr-{value}"))?,
                },
            )
            .await?;
        let name = Name::from_str(&n)?;
        assert_eq!(store.runtime(&scope, &name).await?, Some(runtime.clone()));
        assert_eq!(store.runtimes(&scope).await?, vec![runtime]);
        assert_eq!(store.agent(&scope, &name).await?, Some(agent.clone()));
        assert_eq!(store.agents(&scope).await?, vec![agent]);
        assert_eq!(store.project(&scope, &name).await?, Some(project.clone()));
        assert_eq!(store.projects(&scope).await?, vec![project]);

        let changes = vec![SyncChange {
            action: ChangeAction::Created,
            kind: EntityKind::Agent,
            subject: name.to_string(),
            fogon_id: None,
            remote_id: Some(RemoteId::new(format!("ag-{value}"))?),
        }];
        let recorded = store
            .record_sync_run(NewSyncRun {
                scope: scope.clone(),
                started_at: Timestamp(1),
                finished_at: Timestamp(2),
                outcome: SyncOutcome::Partial,
                changes,
            })
            .await?;
        assert_eq!(store.sync_runs(&scope, 10).await?, vec![recorded]);
    }
    // The `DROP TABLE` payload did nothing.
    let scope = StateScope::new("after")?;
    store
        .insert_runtime(
            &scope,
            NewRuntime {
                name: Name::from_str("still-works")?,
                kind: RuntimeKind::Host,
                remote_id: RemoteId::new("rt")?,
            },
        )
        .await?;
    Ok(())
}

#[tokio::test]
async fn ac10_scopes_with_metacharacters_never_match_each_other() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = SqliteStateStore::open(&db_path(&dir)).await?;
    let insert = |scope: &str| {
        let scope = StateScope::new(scope);
        let store = store.clone();
        async move {
            let scope = scope?;
            store
                .insert_runtime(
                    &scope,
                    NewRuntime {
                        name: Name::from_str("host")?,
                        kind: RuntimeKind::Host,
                        remote_id: RemoteId::new("rt")?,
                    },
                )
                .await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        }
    };
    for scope in ["a%", "a_", "y", "x' OR '1'='1"] {
        insert(scope).await?;
    }
    for scope in ["ab", "a", "x", ""] {
        if let Ok(scope) = StateScope::new(scope) {
            assert!(store.runtimes(&scope).await?.is_empty(), "scope {scope:?}");
        }
    }
    for scope in ["a%", "a_", "y", "x' OR '1'='1"] {
        let found = store.runtimes(&StateScope::new(scope)?).await?;
        assert_eq!(found.len(), 1, "scope {scope:?} sees only its own row");
    }
    Ok(())
}
