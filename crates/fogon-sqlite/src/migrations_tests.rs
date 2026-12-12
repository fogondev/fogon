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
        NewProject, NewRuntime, NewWorkflow, RemoteId, RuntimeKind, StateScope,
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
        // The v1 `agents` table has no `project` column: write the row as that build did.
        drop(runtime.clone());
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO agents (id, scope, name, role, provider, runtime_id, remote_id) \
             VALUES ('00000000-0000-7000-8000-0000000000a1', 's', 'dev', 'developer', 'claude-code', ?, 'a1')",
        )
        .bind(runtime.id.as_str())
        .execute(&mut conn)
        .await
        .expect("agent");
        conn.close().await.expect("close");
        v1.insert_project(
            &scope,
            NewProject {
                name: name("fogon"),
                home_repo: "https://github.com/fogondev/fogon".into(),
                remote_id: remote("p1"),
            },
        )
        .await
        .expect("project");
    }
    let v2 = SqliteStateStore::open(&path).await.expect("open v2");
    let applied = versions(&path).await;
    assert_eq!(applied.len(), 41);
    assert_eq!(applied[0], (1, "create_state_tables".into()));
    assert_eq!(applied[9], (10, "add_routing_escalations".into()));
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
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (42, 'future', 0)",
    )
    .execute(&mut conn)
    .await
    .expect("insert");
    // The dropped store may still hold pooled connections, so closing this one would not fold the WAL.
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut conn)
        .await
        .expect("checkpoint");
    conn.close().await.expect("close");
    let before = std::fs::read(&path).expect("read");

    let error = SqliteStateStore::open(&path).await.expect_err("newer");
    assert_eq!(
        error,
        StateError::NewerSchema {
            found: 42,
            supported: 41,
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

/// Migration 17 on a database written by the previous build (v1..v16): the role model leaves, the
/// rows the new build still needs stay readable and writable.
#[tokio::test]
#[allow(clippy::too_many_lines)] // one fixture, told step by step
async fn migration_17_drops_the_role_model_and_keeps_a_v16_database_working() {
    use fogon_core::approval::application::{ApprovalStore, NewRefusal};
    use fogon_core::approval::domain::Kind;
    use fogon_core::factory::application::StateStore;
    use fogon_core::factory::domain::{NewRuntime, RemoteId, RuntimeKind, StateScope};

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let scope = StateScope::new("s").expect("scope");
    let remote = |v: &str| RemoteId::new(v).expect("remote");
    let runtime_id;
    {
        let v16 = SqliteStateStore::open_with(&path, &migrations()[..16])
            .await
            .expect("open v16");
        let runtime = v16
            .insert_runtime(
                &scope,
                NewRuntime {
                    name: "local".parse().expect("name"),
                    kind: RuntimeKind::Host,
                    remote_id: remote("rt"),
                },
            )
            .await
            .expect("runtime");
        runtime_id = runtime.id.to_string();
        let mut conn = raw(&path).await;
        for sql in [
            // An agent of the old brigade: a role, no project.
            format!("INSERT INTO agents (id, scope, name, role, provider, runtime_id, remote_id) VALUES ('00000000-0000-7000-8000-0000000000a1', 's', 'developer', 'developer', 'claude-code', '{runtime_id}', 'a1')"),
            "INSERT INTO projects (id, scope, name, home_repo, remote_id) VALUES ('00000000-0000-7000-8000-0000000000b1', 's', 'fogon', 'https://github.com/o/r', 'p1')".to_owned(),
            "INSERT INTO project_members (project_id, agent_id, position) VALUES ('00000000-0000-7000-8000-0000000000b1', '00000000-0000-7000-8000-0000000000a1', 0)".to_owned(),
            "INSERT INTO metric_issues (id, scope, remote_id, issue_key, remote_project_id, status, updated_at, last_activity_at, collected_at, timeline_truncated) VALUES ('i', 's', 'i1', 'FOGO-1', 'p1', 'in_dev', 1, 1, 1, 0)".to_owned(),
            "INSERT INTO metric_runs (id, scope, remote_id, remote_issue_id, remote_agent_id, role, status, created_at, started_at, recipe_role) VALUES ('r', 's', 'run1', 'i1', 'a1', 'developer', 'completed', 100, 100, 'developer')".to_owned(),
            "INSERT INTO metric_usage (id, run_id, provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens) VALUES ('u', 'r', 'claude', 'm', 5, 1, 0, 0)".to_owned(),
            "INSERT INTO metric_comments (id, scope, remote_id, remote_issue_id, created_at, author_type) VALUES ('c', 's', 'c1', 'i1', 1, 'member')".to_owned(),
            "INSERT INTO routing (scope, run_id, issue_id, outcome, decided_at) VALUES ('s', 'run1', 'i1', 'ok', 1)".to_owned(),
            "INSERT INTO approval_cards (id, scope, station, role, issue, run, kind, subject, allowable, count, refused_at, status) VALUES ('card1', 's', 'developer', 'developer', 'FOGO-1', 'run1', 'command', 'pnpm', 1, 1, 5, 'open')".to_owned(),
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .execute(&mut conn)
                .await
                .expect(&sql);
        }
    }
    let store = SqliteStateStore::open_with(&path, &migrations()[..17])
        .await
        .expect("open v17");
    let applied = versions(&path).await;
    assert_eq!(applied.last(), Some(&(17, "drop_role_model".into())));
    assert_eq!(applied[16], (17, "drop_role_model".into()));

    // The role columns and the brigade tables are gone.
    let mut conn = raw(&path).await;
    for table in ["agents", "approval_cards", "metric_runs"] {
        assert!(
            !columns_of(&path, table).await.iter().any(|c| c == "role"),
            "{table}"
        );
    }
    assert!(
        columns_of(&path, "metric_runs")
            .await
            .iter()
            .any(|c| c == "project")
    );
    for table in [
        "project_members",
        "metric_comments",
        "routing",
        "routing_move",
    ] {
        let found = sqlx::query("SELECT name FROM sqlite_schema WHERE name = ?")
            .bind(table)
            .fetch_all(&mut conn)
            .await
            .expect("schema");
        assert!(found.is_empty(), "{table} is still there");
    }

    // Legacy rows read through the new ports.
    let agents = store.agents(&scope).await.expect("agents");
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].project, None, "an old agent has no project");
    let run = sqlx::query("SELECT project FROM metric_runs WHERE id = 'r'")
        .fetch_one(&mut conn)
        .await
        .expect("legacy run");
    assert_eq!(run.get::<Option<String>, _>("project"), None);
    let usage = sqlx::query("SELECT input_tokens FROM metric_usage WHERE run_id = 'r'")
        .fetch_one(&mut conn)
        .await
        .expect("legacy usage");
    assert_eq!(usage.get::<i64, _>("input_tokens"), 5);
    let cards = store.cards(&scope, None).await.expect("cards");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].station, "developer");

    // And they still write: archive the old agent, record a refusal for a project agent.
    store
        .remove_agent(&scope, &agents[0].id)
        .await
        .expect("a legacy agent stays archivable");
    let recorded = store
        .record_refusal(
            &scope,
            &NewRefusal {
                station: "fogon".to_owned(),
                issue: None,
                run: "run2".to_owned(),
                kind: Kind::Command,
                subject: Some("make".to_owned()),
                allowable: true,
                at: 10,
            },
            0,
            true,
        )
        .await
        .expect("record");
    assert!(recorded.created);
}

async fn columns_of(path: &Path, table: &str) -> Vec<String> {
    let sql = format!("SELECT name FROM pragma_table_info('{table}')");
    let mut conn = raw(path).await;
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(&mut conn)
        .await
        .expect("columns")
        .iter()
        .map(|r| r.get::<String, _>(0))
        .collect()
}

/// The migration that drops copies the file first, once, and the copy is the v16 database.
#[tokio::test]
async fn a_dropping_migration_backs_the_file_up_once_and_the_copy_is_the_old_schema() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let backup = dir.path().join("state.db.before-v17.bak");
    {
        let v16 = SqliteStateStore::open_with(&path, &migrations()[..16])
            .await
            .expect("open v16");
        drop(v16);
        let mut conn = raw(&path).await;
        sqlx::query("INSERT INTO metric_issues (id, scope, remote_id, issue_key, remote_project_id, status, updated_at, last_activity_at, collected_at, timeline_truncated) VALUES ('i', 's', 'i1', 'FOGO-1', 'p1', 'in_dev', 1, 1, 1, 0)")
            .execute(&mut conn)
            .await
            .expect("legacy row");
        sqlx::query("INSERT INTO metric_runs (id, scope, remote_id, remote_issue_id, remote_agent_id, role, status, created_at, started_at) VALUES ('r', 's', 'run1', 'i1', 'a1', 'developer', 'completed', 100, 100)")
            .execute(&mut conn)
            .await
            .expect("legacy run");
    }
    assert!(!backup.exists(), "no backup before the migration");

    SqliteStateStore::open_with(&path, &migrations()[..17])
        .await
        .expect("migrate to v17");
    assert!(backup.exists(), "the copy is next to the database");
    let before = std::fs::read(&backup).expect("read the copy");

    // The copy is the v16 database: the dropped tables and the legacy rows are in it.
    let mut conn = raw(&backup).await;
    let tables: Vec<String> = sqlx::query("SELECT name FROM sqlite_master WHERE type = 'table'")
        .fetch_all(&mut conn)
        .await
        .expect("tables")
        .iter()
        .map(|row| row.get("name"))
        .collect();
    assert!(tables.contains(&"project_members".to_owned()), "{tables:?}");
    assert!(tables.contains(&"metric_comments".to_owned()), "{tables:?}");
    let role: String = sqlx::query("SELECT role FROM metric_runs WHERE id = 'r'")
        .fetch_one(&mut conn)
        .await
        .expect("legacy run is in the copy")
        .get("role");
    assert_eq!(role, "developer");
    drop(conn);
    let before = {
        let after_read = std::fs::read(&backup).expect("read the copy again");
        assert_eq!(after_read.len(), before.len());
        after_read
    };

    // A second open does not touch it, and the migrated database lost the role.
    SqliteStateStore::open_with(&path, &migrations()[..17])
        .await
        .expect("second open");
    assert_eq!(std::fs::read(&backup).expect("copy"), before);
    let mut live = raw(&path).await;
    let has_role =
        sqlx::query("SELECT 1 FROM pragma_table_info('metric_runs') WHERE name = 'role'")
            .fetch_optional(&mut live)
            .await
            .expect("pragma");
    assert!(has_role.is_none());
}

/// A new database has nothing to lose: no copy.
#[tokio::test]
async fn a_new_database_is_not_backed_up() {
    let dir = tempfile::tempdir().expect("tempdir");
    SqliteStateStore::open(&db_path(&dir)).await.expect("open");
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.contains(".bak")), "{names:?}");
}

#[tokio::test]
async fn migration_20_adds_the_work_tables_and_keeps_every_existing_row() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v19 = SqliteStateStore::open_with(&path, &migrations()[..19])
            .await
            .expect("open v19");
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO problems (id, project, kind, summary, key, count, first_seen_at, last_seen_at, status) \
             VALUES ('p1', 'proj', 'tool', 'boom', 'boom', 1, 1, 1, 'open')",
        )
        .execute(&mut conn)
        .await
        .expect("insert");
        drop(conn);
        drop(v19);
    }
    let store = SqliteStateStore::open(&path).await.expect("open v20");
    let mut conn = raw(&path).await;
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    for table in [
        "work_projects",
        "work_tickets",
        "work_messages",
        "work_runs",
        "work_run_events",
    ] {
        let count: i64 = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&mut conn)
            .await
            .expect(table)
            .get(0);
        assert_eq!(count, 0, "{table}");
    }
    let kept: i64 = sqlx::query("SELECT count(*) FROM problems")
        .fetch_one(&mut conn)
        .await
        .expect("problems")
        .get(0);
    assert_eq!(kept, 1);
    drop(store);
}

#[tokio::test]
async fn migration_22_adds_the_project_config_columns_and_keeps_the_existing_projects() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v21 = SqliteStateStore::open_with(&path, &migrations()[..21])
            .await
            .expect("open v21");
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number) \
             VALUES ('old', 'OLD', 1, 'claude-code', 0, 0)",
        )
        .execute(&mut conn)
        .await
        .expect("insert");
        drop(conn);
        drop(v21);
    }
    let store = SqliteStateStore::open(&path).await.expect("open v22");
    let mut conn = raw(&path).await;
    let row = sqlx::query(
        "SELECT limits_tokens, model, effort, system_prompt, repos FROM work_projects WHERE name = 'old'",
    )
    .fetch_one(&mut conn)
    .await
    .expect("row");
    assert!(row.get::<Option<i64>, _>(0).is_none());
    for column in 1..5 {
        assert!(row.get::<Option<String>, _>(column).is_none());
    }
    drop(store);
}

/// Migration 23 on a database written by the previous build (v22): what the old collector kept is
/// dropped with a copy of the file first, and the tables the new build reads are untouched.
#[tokio::test]
async fn migration_23_drops_the_collected_work_and_keeps_the_rest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let backup = dir.path().join("state.db.before-v23.bak");
    {
        let v22 = SqliteStateStore::open_with(&path, &migrations()[..22])
            .await
            .expect("open v22");
        drop(v22);
        let mut conn = raw(&path).await;
        for sql in [
            "INSERT INTO metric_issues (id, scope, remote_id, issue_key, remote_project_id, status, updated_at, last_activity_at, collected_at, timeline_truncated) VALUES ('i', 's', 'i1', 'FOGO-1', 'p1', 'in_dev', 1, 1, 1, 0)",
            "INSERT INTO metric_runs (id, scope, remote_id, remote_issue_id, remote_agent_id, status, created_at, started_at) VALUES ('r', 's', 'run1', 'i1', 'a1', 'completed', 100, 100)",
            "INSERT INTO metric_usage (id, run_id, provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens) VALUES ('u', 'r', 'claude', 'm', 5, 1, 0, 0)",
            "INSERT INTO chats (scope, project, remote_session_id, agent_id, created_at) VALUES ('s', 'p1', 'c1', 'a1', 1)",
            "INSERT INTO skill_loads (project, task, skill, loaded_at) VALUES ('p1', 't1', 'security', 1)",
            "INSERT INTO chat_tasks (scope, remote_session_id, task_id) VALUES ('s', 'c1', 't1')",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .execute(&mut conn)
                .await
                .expect(sql);
        }
    }
    assert!(!backup.exists(), "no copy before the migration");

    SqliteStateStore::open(&path).await.expect("migrate to v23");
    let applied = versions(&path).await;
    assert_eq!(applied[22], (23, "drop_collected_work".into()));
    let mut conn = raw(&path).await;
    for table in [
        "metric_issues",
        "metric_runs",
        "metric_usage",
        "metric_status_changes",
        "chats",
        "chat_sessions",
    ] {
        let found = sqlx::query("SELECT name FROM sqlite_schema WHERE name = ?")
            .bind(table)
            .fetch_all(&mut conn)
            .await
            .expect("schema");
        assert!(found.is_empty(), "{table} is still there");
    }
    // What the new build reads is still there, rows included.
    for table in ["skill_loads", "chat_tasks"] {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT 1 FROM {table}")))
            .fetch_all(&mut conn)
            .await
            .expect("table");
        assert_eq!(rows.len(), 1, "{table}");
    }
    // The copy is the v22 database, with the collected rows in it.
    assert!(backup.exists(), "the copy is next to the database");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&backup)
            .expect("backup")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "the copy is private");
    }
    let mut old = raw(&backup).await;
    let usage = sqlx::query("SELECT input_tokens FROM metric_usage WHERE id = 'u'")
        .fetch_one(&mut old)
        .await
        .expect("the usage row is in the copy");
    assert_eq!(usage.get::<i64, _>("input_tokens"), 5);
}

/// Migration 24 on a database written by the previous build (v23): the projects it holds land in
/// the `default` workspace, which now exists, and a new project defaults to it too (D148).
#[tokio::test]
async fn migration_24_puts_every_existing_project_in_the_default_workspace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v23 = SqliteStateStore::open_with(&path, &migrations()[..23])
            .await
            .expect("open v23");
        drop(v23);
        let mut conn = raw(&path).await;
        for sql in [
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number) VALUES ('old', 'OLD', 1, 'claude-code', 0, 3)",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number) VALUES ('older', 'OLDR', 2, 'claude-code', 1, 0)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .execute(&mut conn)
                .await
                .expect(sql);
        }
    }
    SqliteStateStore::open_with(&path, &migrations()[..24])
        .await
        .expect("migrate to v24");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(24, "add_workspaces".into()))
    );
    let mut conn = raw(&path).await;
    let projects =
        sqlx::query("SELECT name, workspace, next_number FROM work_projects ORDER BY name")
            .fetch_all(&mut conn)
            .await
            .expect("projects");
    let seen: Vec<(String, String, i64)> = projects
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        seen,
        [
            ("old".to_owned(), "default".to_owned(), 3),
            ("older".to_owned(), "default".to_owned(), 0)
        ]
    );
    let workspaces = sqlx::query("SELECT name FROM workspaces")
        .fetch_all(&mut conn)
        .await
        .expect("workspaces");
    assert_eq!(
        workspaces
            .iter()
            .map(|r| r.get::<String, _>(0))
            .collect::<Vec<_>>(),
        ["default"]
    );
    // A project inserted without a workspace (the previous build's statement) defaults to it.
    sqlx::query(
        "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number) VALUES ('fresh', 'FR', 1, 'claude-code', 0, 0)",
    )
    .execute(&mut conn)
    .await
    .expect("insert");
    let fresh: String = sqlx::query("SELECT workspace FROM work_projects WHERE name = 'fresh'")
        .fetch_one(&mut conn)
        .await
        .expect("fresh")
        .get(0);
    assert_eq!(fresh, "default");
}

/// Migration 25 on a database written by the previous build (v24): every token and runtime lands
/// in `default`, an admin stays an admin (it is not made an operator), and the operator's token,
/// which has no workspace, is a NULL one (D140).
#[tokio::test]
async fn migration_25_puts_every_token_and_runtime_in_the_default_workspace() {
    use fogon_core::work::application::{AuthStore, TokenKind};
    use fogon_core::work::domain::WorkspaceName;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v24 = SqliteStateStore::open_with(&path, &migrations()[..24])
            .await
            .expect("open v24");
        drop(v24);
        let mut conn = raw(&path).await;
        for sql in [
            "INSERT INTO auth_tokens (id, kind, label, hash, runtime, created_at) VALUES ('t-admin', 'admin', 'root', 'h1', NULL, 1)",
            "INSERT INTO auth_tokens (id, kind, label, hash, runtime, created_at) VALUES ('t-user', 'user', 'app', 'h2', NULL, 1)",
            "INSERT INTO auth_tokens (id, kind, label, hash, runtime, created_at, expires_at) VALUES ('t-reg', 'registration', 'boot', 'h3', NULL, 1, 99)",
            "INSERT INTO auth_tokens (id, kind, label, hash, runtime, created_at) VALUES ('t-rt', 'runtime', 'mac', 'h4', 'rt-1', 1)",
            "INSERT INTO orch_runtimes (id, name, labels, providers, launchers, capacity, registered_at, last_seen_at) VALUES ('rt-1', 'mac', '', 'claude-code', 'host', 2, 1, 1)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .execute(&mut conn)
                .await
                .expect(sql);
        }
    }
    let store = crate::SqliteWorkStore::on(
        SqliteStateStore::open_with(&path, &migrations()[..25])
            .await
            .expect("migrate to v25"),
    );
    assert_eq!(
        versions(&path).await.last(),
        Some(&(25, "add_workspace_to_auth".into()))
    );
    let default = Some(WorkspaceName::default());
    for (id, kind) in [
        ("t-admin", TokenKind::Admin),
        ("t-user", TokenKind::User),
        ("t-reg", TokenKind::Registration),
        ("t-rt", TokenKind::Runtime),
    ] {
        let token = store.token(id).await.expect("read").expect("kept");
        assert_eq!(
            (token.kind, token.workspace),
            (kind, default.clone()),
            "{id}"
        );
    }
    // The store of this build reads `public_key` (migration 29), so the runtime is read through it.
    let current = crate::SqliteWorkStore::open(&path).await.expect("current");
    let runtime = current.runtime("rt-1").await.expect("read").expect("kept");
    assert_eq!(runtime.workspace, WorkspaceName::default());
    assert_eq!(
        runtime.public_key, None,
        "a runtime of before has no key yet"
    );
    // Nothing became an operator, and the operator's own token is stored without a workspace.
    let mut conn = raw(&path).await;
    let operators: i64 = sqlx::query("SELECT COUNT(*) FROM auth_tokens WHERE kind = 'operator'")
        .fetch_one(&mut conn)
        .await
        .expect("count")
        .get(0);
    assert_eq!(operators, 0);
    sqlx::query(
        "INSERT INTO auth_tokens (id, kind, label, hash, workspace, created_at) VALUES ('t-op', 'operator', 'init', 'h5', NULL, 2)",
    )
    .execute(&mut conn)
    .await
    .expect("an operator token has a NULL workspace");
    let operator = store.token("t-op").await.expect("read").expect("op");
    assert_eq!(
        (operator.kind, operator.workspace),
        (TokenKind::Operator, None)
    );
    // The previous build's statement, with no workspace, still lands in `default`.
    sqlx::query(
        "INSERT INTO auth_tokens (id, kind, label, hash, created_at) VALUES ('t-old', 'user', 'old', 'h6', 2)",
    )
    .execute(&mut conn)
    .await
    .expect("insert");
    let old = store.token("t-old").await.expect("read").expect("old");
    assert_eq!(old.workspace, default);
}

/// Migration 26 on a database written by the previous build (v25): every project gets an agent
/// made from its profile and points to it as its default (D138); tickets and runs are untouched.
#[tokio::test]
#[allow(clippy::too_many_lines)] // one fixture, told step by step
async fn migration_26_turns_every_project_profile_into_its_default_agent() {
    use fogon_core::work::application::WorkStore;
    use fogon_core::work::domain::{AgentName, WorkspaceName};

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    let tickets_and_runs = |path: PathBuf| async move {
        let mut conn = raw(&path).await;
        let mut rows = Vec::new();
        for sql in [
            "SELECT id, project, number, key, title, status, rev FROM work_tickets ORDER BY id",
            "SELECT id, ticket, project, status, required_provider, max_minutes, rev FROM work_runs ORDER BY id",
        ] {
            for row in sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .fetch_all(&mut conn)
                .await
                .expect(sql)
            {
                rows.push(format!(
                    "{:?}",
                    (0..7)
                        .map(|i| row
                            .try_get::<String, _>(i)
                            .or_else(|_| row.try_get::<i64, _>(i).map(|n| n.to_string()))
                            .expect("column"))
                        .collect::<Vec<_>>()
                ));
            }
        }
        rows
    };
    {
        let v25 = SqliteStateStore::open_with(&path, &migrations()[..25])
            .await
            .expect("open v25");
        drop(v25);
        let mut conn = raw(&path).await;
        for sql in [
            "INSERT INTO workspaces (name, created_at) VALUES ('team', 1)",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, model, effort, limits_minutes, limits_tokens, system_prompt, runtime, label, workspace) \
             VALUES ('fogon', 'FOGO', 2, 'claude-code', 1, 1, 'opus', 'high', 60, 400000, 'You are the agent.', 'mac', 'gpu', 'default')",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) \
             VALUES ('Odd_Name.v2', 'ODD', 1, 'claude-code', 0, 0, 'team')",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) \
             VALUES ('t1', 'fogon', 1, 'FOGO-1', 'hello', '', 'in_progress', 'chat', 0, 1, 1, 3)",
            "INSERT INTO work_runs (id, ticket, project, attempt, status, required_provider, retry_lost, max_minutes, cancel_requested, messages_to, input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens, queued_at, rev) \
             VALUES ('r1', 't1', 'fogon', 1, 'queued', 'claude-code', 0, 240, 0, 0, 0, 0, 0, 0, 1, 2)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .execute(&mut conn)
                .await
                .expect(sql);
        }
    }
    let before = tickets_and_runs(path.clone()).await;
    assert_eq!(before.len(), 2);

    drop(
        SqliteStateStore::open_with(&path, &migrations()[..26])
            .await
            .expect("migrate to v26"),
    );
    assert_eq!(
        versions(&path).await.last(),
        Some(&(26, "add_agents".into()))
    );
    assert_eq!(tickets_and_runs(path.clone()).await, before);
    // Read through the store of today, which also takes migration 29 (the guardrails column).
    let store = crate::SqliteWorkStore::open(&path).await.expect("open");

    let default = WorkspaceName::default();
    let team = WorkspaceName::new("team").expect("name");
    let fogon = store.project("fogon").await.expect("read").expect("kept");
    assert_eq!(
        fogon.default_agent,
        Some(AgentName::new("fogon-agent").expect("name"))
    );
    let agent = store
        .agent(&default, &AgentName::new("fogon-agent").expect("name"))
        .await
        .expect("read")
        .expect("created");
    assert_eq!(
        agent.profile, fogon.profile,
        "the profile is copied as it was"
    );
    assert_eq!(agent.profile.model.as_deref(), Some("opus"));
    assert_eq!(agent.profile.effort.as_deref(), Some("high"));
    assert_eq!(
        (agent.profile.limits_minutes, agent.profile.limits_tokens),
        (Some(60), Some(400_000))
    );
    assert_eq!(agent.profile.runtime.as_deref(), Some("mac"));
    assert_eq!(agent.profile.label.as_deref(), Some("gpu"));
    assert!(agent.profile.retry_lost);
    assert_eq!(
        agent.profile.system_prompt.as_deref(),
        Some("You are the agent.")
    );
    assert!(agent.instructions.is_empty() && agent.skills.is_empty());
    assert_eq!(
        (agent.template.as_deref(), agent.max_parallel_runs),
        (None, None)
    );
    assert!(!agent.talk.enabled);
    assert_eq!(
        agent.talk_settings,
        fogon_core::work::domain::TalkSettings::default(),
        "an agent from before migration 32 talks with its own model and the default budget"
    );
    assert_eq!(store.agents(&default).await.expect("list").len(), 1);

    // A name that is not a valid agent name is made valid; the agent lives in the project's workspace.
    let odd = store
        .project("Odd_Name.v2")
        .await
        .expect("read")
        .expect("kept");
    let odd_agent = AgentName::new("odd-name-v2-agent").expect("name");
    assert_eq!(odd.default_agent, Some(odd_agent.clone()));
    assert!(
        store
            .agent(&team, &odd_agent)
            .await
            .expect("read")
            .is_some()
    );
    assert_eq!(store.agents(&team).await.expect("list").len(), 1);
}

/// Migration 27 on a database written by the previous build (v26): every project assigns its
/// default agent and every ticket takes it; runs and every other ticket column are untouched.
#[tokio::test]
#[allow(clippy::too_many_lines)] // one fixture, told step by step
async fn migration_27_assigns_each_default_agent_and_gives_it_the_tickets_of_its_project() {
    use fogon_core::work::application::WorkStore;
    use fogon_core::work::domain::{AgentName, WorkspaceName};

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v25 = SqliteStateStore::open_with(&path, &migrations()[..25])
            .await
            .expect("open v25");
        drop(v25);
        let mut conn = raw(&path).await;
        for sql in [
            "INSERT INTO workspaces (name, created_at) VALUES ('team', 1)",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) \
             VALUES ('fogon', 'FOGO', 1, 'claude-code', 0, 2, 'default')",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) \
             VALUES ('crew', 'CREW', 1, 'claude-code', 0, 1, 'team')",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) \
             VALUES ('t1', 'fogon', 1, 'FOGO-1', 'hello', '', 'in_progress', 'chat', 0, 1, 1, 3)",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) \
             VALUES ('t2', 'fogon', 2, 'FOGO-2', 'again', '', 'done', 'cli', 0, 2, 2, 5)",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) \
             VALUES ('t3', 'crew', 1, 'CREW-1', 'abroad', '', 'backlog', 'api', 0, 3, 3, 0)",
            "INSERT INTO work_runs (id, ticket, project, attempt, status, required_provider, retry_lost, max_minutes, cancel_requested, messages_to, input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens, queued_at, rev) \
             VALUES ('r1', 't1', 'fogon', 1, 'queued', 'claude-code', 0, 240, 0, 0, 0, 0, 0, 0, 1, 2)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .execute(&mut conn)
                .await
                .expect(sql);
        }
    }
    // Migration 26 gives each project its default agent; the file stays at v26.
    drop(
        SqliteStateStore::open_with(&path, &migrations()[..26])
            .await
            .expect("migrate to v26"),
    );
    assert_eq!(
        versions(&path).await.last(),
        Some(&(26, "add_agents".into()))
    );
    let columns = |path: PathBuf| async move {
        let mut conn = raw(&path).await;
        let mut rows = Vec::new();
        for sql in [
            "SELECT id, project, number, key, title, status, rev FROM work_tickets ORDER BY id",
            "SELECT id, ticket, project, status, required_provider, max_minutes, rev FROM work_runs ORDER BY id",
        ] {
            for row in sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
                .fetch_all(&mut conn)
                .await
                .expect(sql)
            {
                rows.push(format!(
                    "{:?}",
                    (0..7)
                        .map(|i| row
                            .try_get::<String, _>(i)
                            .or_else(|_| row.try_get::<i64, _>(i).map(|n| n.to_string()))
                            .expect("column"))
                        .collect::<Vec<_>>()
                ));
            }
        }
        rows
    };
    let before = columns(path.clone()).await;
    assert_eq!(before.len(), 4);

    let store = crate::SqliteWorkStore::open(&path)
        .await
        .expect("migrate to v27");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    assert_eq!(columns(path.clone()).await, before, "nothing else moved");

    let name = |text: &str| AgentName::new(text).expect("name");
    for (id, agent) in [
        ("t1", "fogon-agent"),
        ("t2", "fogon-agent"),
        ("t3", "crew-agent"),
    ] {
        let ticket = store
            .ticket(&fogon_core::work::domain::TicketId::new(id))
            .await
            .expect("read")
            .expect("kept");
        assert_eq!(ticket.agent, Some(name(agent)), "{id}");
    }
    assert_eq!(
        store.agents_of_project("fogon").await.expect("list"),
        [name("fogon-agent")]
    );
    assert_eq!(
        store.agents_of_project("crew").await.expect("list"),
        [name("crew-agent")]
    );
    assert_eq!(
        store
            .projects_of_agent(
                &WorkspaceName::new("team").expect("name"),
                &name("crew-agent")
            )
            .await
            .expect("list"),
        ["crew"]
    );
    assert_eq!(
        store
            .projects_of_agent(&WorkspaceName::default(), &name("crew-agent"))
            .await
            .expect("list"),
        Vec::<String>::new(),
        "the assignment carries the project's workspace"
    );
}

/// Migration 28 on a database written by the previous build (v27): the audit table and its index
/// appear, nothing that was there moves, and the log takes entries.
#[tokio::test]
async fn migration_28_adds_the_audit_log_and_keeps_what_was_there() {
    use fogon_core::work::application::{
        Actor, ActorKind, AuditEntry, AuditLog, AuditOutcome, AuditQuery,
    };
    use fogon_core::work::domain::WorkspaceName;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    drop(
        SqliteStateStore::open_with(&path, &migrations()[..27])
            .await
            .expect("open v27"),
    );
    assert_eq!(
        versions(&path).await.last(),
        Some(&(27, "add_ticket_agents".into()))
    );
    {
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) \
             VALUES ('fogon', 'FOGO', 1, 'claude-code', 0, 2, 'default')",
        )
        .execute(&mut conn)
        .await
        .expect("project");
        let none: Option<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE name = 'audit_log'")
                .fetch_optional(&mut conn)
                .await
                .expect("look");
        assert!(none.is_none(), "v27 has no audit log");
    }

    let store = crate::SqliteWorkStore::open(&path)
        .await
        .expect("migrate to v28");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let mut conn = raw(&path).await;
    for name in ["audit_log", "idx_audit_log_workspace"] {
        let found: Option<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE name = ?")
                .bind(name)
                .fetch_optional(&mut conn)
                .await
                .expect("look");
        assert!(found.is_some(), "{name} exists");
    }
    let projects: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM work_projects")
        .fetch_one(&mut conn)
        .await
        .expect("count");
    assert_eq!(projects.0, 1, "what was there stays");

    let entry = AuditEntry {
        id: 0,
        at: 7,
        workspace: None,
        actor: Actor {
            kind: ActorKind::Operator,
            id: "tok".into(),
            label: "op".into(),
        },
        action: "workspace.create".into(),
        subject: "acme".into(),
        outcome: AuditOutcome::Refused(403),
    };
    store.append(&entry).await.expect("append");
    let page = store
        .list(&AuditQuery {
            workspace: WorkspaceName::default(),
            with_operator_level: true,
            before: None,
            limit: 10,
        })
        .await
        .expect("list");
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].action, "workspace.create");
}

/// Migration 29 on a database written by the previous build (v28): both tables gain a nullable
/// `guardrails` column, nothing that was there moves, and an old row reads back with none.
#[tokio::test]
async fn migration_29_adds_the_guardrails_columns_and_keeps_what_was_there() {
    use fogon_core::work::application::WorkStore;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    drop(
        SqliteStateStore::open_with(&path, &migrations()[..28])
            .await
            .expect("open v28"),
    );
    assert_eq!(
        versions(&path).await.last(),
        Some(&(28, "add_audit_log".into()))
    );
    {
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) \
             VALUES ('fogon', 'FOGO', 1, 'claude-code', 0, 2, 'default')",
        )
        .execute(&mut conn)
        .await
        .expect("project");
        for table in ["work_agents", "work_projects"] {
            let columns: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT cid, name FROM pragma_table_info('{table}') WHERE name = 'guardrails'"
            )))
            .fetch_all(&mut conn)
            .await
            .expect("look");
            assert!(columns.is_empty(), "v28 has no guardrails in {table}");
        }
    }

    let store = crate::SqliteWorkStore::open(&path)
        .await
        .expect("migrate to v29");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let mut conn = raw(&path).await;
    for table in ["work_agents", "work_projects"] {
        let column: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT name, \"notnull\" FROM pragma_table_info('{table}') WHERE name = 'guardrails'"
        )))
        .fetch_all(&mut conn)
        .await
        .expect("look");
        assert_eq!(
            column,
            vec![("guardrails".to_owned(), 0)],
            "{table}: nullable"
        );
    }
    let old = store.project("fogon").await.expect("read").expect("kept");
    assert!(old.guardrails.is_empty(), "an old row has none");
}

/// Migration 30 on a database written by the previous build (v29): the conversation tables appear
/// empty, nothing that was there moves, and a conversation round-trips through the store.
#[tokio::test]
#[allow(clippy::too_many_lines)] // one story: v29 file, migrate, read back, write
async fn migration_30_adds_the_conversation_tables_and_keeps_what_was_there() {
    use fogon_core::work::application::{ConversationFilter, WorkStore};
    use fogon_core::work::domain::{
        Agent, AgentName, AgentProfile, Author, Conversation, ConversationId, KeyPrefix,
        NewConversationMessage, WorkspaceName,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    drop(
        SqliteStateStore::open_with(&path, &migrations()[..29])
            .await
            .expect("open v29"),
    );
    assert_eq!(
        versions(&path).await.last(),
        Some(&(29, "add_guardrails".into()))
    );
    {
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) \
             VALUES ('fogon', 'FOGO', 1, 'claude-code', 0, 2, 'default')",
        )
        .execute(&mut conn)
        .await
        .expect("project");
        let tables: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM sqlite_master WHERE name IN ('work_conversations', 'work_conversation_messages')",
        )
        .fetch_all(&mut conn)
        .await
        .expect("look");
        assert!(tables.is_empty(), "v29 has no conversation tables");
    }

    let store = crate::SqliteWorkStore::open(&path)
        .await
        .expect("migrate to v30");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let mut conn = raw(&path).await;
    for table in ["work_conversations", "work_conversation_messages"] {
        let count: (i64,) =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                .fetch_one(&mut conn)
                .await
                .expect("count");
        assert_eq!(count.0, 0, "{table} starts empty");
    }
    let kept = store.project("fogon").await.expect("read").expect("kept");
    assert_eq!(kept.key_prefix, KeyPrefix::new("FOGO").expect("prefix"));

    let workspace = WorkspaceName::default();
    let agent = AgentName::new("dev").expect("agent");
    store
        .put_agent(&Agent::new(
            workspace.clone(),
            agent.clone(),
            AgentProfile::new("claude-code"),
            1,
        ))
        .await
        .expect("agent");
    let conversation = Conversation::open(
        ConversationId::new("c-1"),
        workspace.clone(),
        agent,
        None,
        "hello",
        5,
    )
    .expect("conversation");
    store.open_conversation(&conversation).await.expect("open");
    store
        .append_conversation_message(
            NewConversationMessage::new(ConversationId::new("c-1"), Author::Human, "hi", 6)
                .expect("message"),
        )
        .await
        .expect("append");
    let listed = store
        .conversations(&workspace, &ConversationFilter::default(), 10)
        .await
        .expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].updated_at, 6);
}

/// Migration 33: runtimes get a nullable public key, and the secrets table holds one ciphertext
/// per runtime and no plaintext column.
#[tokio::test]
async fn migration_33_adds_runtime_keys_and_the_secrets_table_and_keeps_what_was_there() {
    use fogon_core::work::application::AuthStore;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v32 = SqliteStateStore::open_with(&path, &migrations()[..32])
            .await
            .expect("open v32");
        drop(v32);
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO orch_runtimes (id, name, labels, providers, launchers, capacity, workspace, registered_at, last_seen_at) VALUES ('rt-1', 'mac', '', 'claude-code', 'host', 2, 'default', 1, 1)",
        )
        .execute(&mut conn)
        .await
        .expect("runtime");
    }
    let store = crate::SqliteWorkStore::open(&path)
        .await
        .expect("migrate to v29");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let runtime = store.runtime("rt-1").await.expect("read").expect("kept");
    assert_eq!(
        (runtime.name.as_str(), runtime.public_key.clone()),
        ("mac", None)
    );
    assert!(store.set_runtime_key("rt-1", "age1abc").await.expect("set"));
    let mut conn = raw(&path).await;
    let columns: Vec<String> = sqlx::query("SELECT name FROM pragma_table_info('orch_secrets')")
        .fetch_all(&mut conn)
        .await
        .expect("columns")
        .iter()
        .map(|row| row.get::<String, _>(0))
        .collect();
    assert_eq!(
        columns,
        [
            "workspace",
            "scope",
            "name",
            "runtime",
            "ciphertext",
            "created_at",
            "updated_at"
        ]
    );
}

/// Migration 34: the proposals table, the ticket's conversation link and the conversation's
/// `agent_deleted` mark; what was there stays, and the new columns read as none and false.
#[tokio::test]
async fn migration_34_adds_proposals_and_the_two_links_and_keeps_what_was_there() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v33 = SqliteStateStore::open_with(&path, &migrations()[..33])
            .await
            .expect("open v33");
        drop(v33);
        let mut conn = raw(&path).await;
        sqlx::query(
            "INSERT INTO work_conversations (id, workspace, agent, project, title, provider_session, status, created_at, updated_at) VALUES ('c1', 'default', 'dev', NULL, 'old', NULL, 'open', 1, 1)",
        )
        .execute(&mut conn)
        .await
        .expect("conversation");
    }
    let _store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let mut conn = raw(&path).await;
    let columns: Vec<String> =
        sqlx::query("SELECT name FROM pragma_table_info('work_ticket_proposals')")
            .fetch_all(&mut conn)
            .await
            .expect("columns")
            .iter()
            .map(|row| row.get::<String, _>(0))
            .collect();
    assert_eq!(
        columns,
        [
            "id",
            "conversation",
            "status",
            "title",
            "description",
            "criteria",
            "children",
            "tickets",
            "created_at",
            "decided_at"
        ]
    );
    for query in [
        "SELECT COUNT(*) FROM pragma_table_info('work_tickets') WHERE name = 'conversation'",
        "SELECT COUNT(*) FROM pragma_table_info('work_conversations') WHERE name = 'agent_deleted'",
    ] {
        let found: i64 = sqlx::query(query)
            .fetch_one(&mut conn)
            .await
            .expect("count")
            .get(0);
        assert_eq!(found, 1, "{query}");
    }
    let kept = crate::SqliteWorkStore::open(&path).await.expect("reopen");
    let old = fogon_core::work::application::WorkStore::conversation(
        &kept,
        &fogon_core::work::domain::ConversationId::new("c1"),
    )
    .await
    .expect("read")
    .expect("kept");
    assert!(
        !old.agent_deleted,
        "a conversation from before is not marked"
    );
}

/// Migration 35: the agent a run was queued for (L51). A run takes the agent its ticket names, else
/// the default agent of its project, else none; a turn takes its conversation's agent; what was
/// there stays.
#[tokio::test]
async fn migration_35_backfills_the_agent_of_old_runs_and_turns() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v34 = SqliteStateStore::open_with(&path, &migrations()[..34])
            .await
            .expect("open v34");
        drop(v34);
        let mut conn = raw(&path).await;
        let run = |id: &str, ticket: &str, project: &str| {
            format!(
                "INSERT INTO work_runs (id, ticket, project, attempt, status, required_provider, retry_lost, max_minutes, cancel_requested, messages_to, input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens, queued_at, rev) \
                 VALUES ('{id}', '{ticket}', '{project}', 1, 'queued', 'claude-code', 0, 240, 0, 0, 0, 0, 0, 0, 1, 0)"
            )
        };
        let ticket = |id: &str, number: u32, project: &str, agent: &str| {
            format!(
                "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev, agent) \
                 VALUES ('{id}', '{project}', {number}, '{id}', 't', '', 'todo', 'api', 0, 1, 1, 0, {agent})"
            )
        };
        for sql in [
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace, default_agent) VALUES ('fogon', 'FOGO', 1, 'claude-code', 0, 1, 'default', 'dev')".to_owned(),
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) VALUES ('bare', 'BARE', 1, 'claude-code', 0, 1, 'default')".to_owned(),
            ticket("t1", 1, "fogon", "'qa'"),
            ticket("t2", 2, "fogon", "NULL"),
            ticket("t3", 1, "bare", "NULL"),
            run("r1", "t1", "fogon"),
            run("r2", "t2", "fogon"),
            run("r3", "t3", "bare"),
            "INSERT INTO work_conversations (id, workspace, agent, project, title, provider_session, status, created_at, updated_at) VALUES ('c1', 'default', 'ops', NULL, 'old', NULL, 'open', 1, 1)".to_owned(),
            "INSERT INTO work_conversation_turns (id, conversation, project, attempt, status, required_provider, retry_lost, max_minutes, cancel_requested, messages_to, input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens, queued_at, rev) VALUES ('u1', 'c1', 'fogon', 1, 'queued', 'claude-code', 0, 240, 0, 0, 0, 0, 0, 0, 1, 0)".to_owned(),
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .execute(&mut conn)
                .await
                .expect(&sql);
        }
    }
    let store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let agent_of = |run: &'static str| {
        let store = &store;
        async move {
            let id = fogon_core::work::domain::RunId::new(run);
            let read = if run.starts_with('u') {
                fogon_core::work::application::WorkStore::turn(store, &id).await
            } else {
                fogon_core::work::application::WorkStore::run(store, &id).await
            };
            read.expect("read")
                .expect("kept")
                .agent
                .map(|a| a.to_string())
        }
    };
    assert_eq!(agent_of("r1").await.as_deref(), Some("qa"), "its ticket's");
    assert_eq!(agent_of("r2").await.as_deref(), Some("dev"), "the default");
    assert_eq!(agent_of("r3").await, None, "no agent to find");
    assert_eq!(agent_of("u1").await.as_deref(), Some("ops"), "the turn's");
}

/// Migration 36: the nullable `sandbox_image` column of agents; an agent from before reads it as
/// none (the machine's image), and one written after keeps what it was given.
#[tokio::test]
async fn migration_36_adds_the_agent_sandbox_image_and_old_agents_read_none() {
    use fogon_core::work::application::WorkStore;
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v34 = SqliteStateStore::open_with(&path, &migrations()[..34])
            .await
            .expect("open v34");
        drop(v34);
        let mut conn = raw(&path).await;
        sqlx::query("INSERT INTO workspaces (name, created_at) VALUES ('default', 1) ON CONFLICT DO NOTHING")
            .execute(&mut conn)
            .await
            .expect("workspace");
        sqlx::query(
            "INSERT INTO work_agents (workspace, name, instructions, provider, retry_lost, skills, talk_enabled, created_at, updated_at) VALUES ('default', 'dev', '', 'claude-code', 0, '', 0, 1, 1)",
        )
        .execute(&mut conn)
        .await
        .expect("agent");
    }
    let store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let default = fogon_core::work::domain::WorkspaceName::default();
    let name = fogon_core::work::domain::AgentName::new("dev").expect("name");
    let mut agent = store
        .agent(&default, &name)
        .await
        .expect("read")
        .expect("kept");
    assert_eq!(agent.sandbox_image, None);
    agent.sandbox_image = Some("fogon-sandbox:dev".to_owned());
    store.put_agent(&agent).await.expect("write");
    let again = store
        .agent(&default, &name)
        .await
        .expect("read")
        .expect("there");
    assert_eq!(again.sandbox_image.as_deref(), Some("fogon-sandbox:dev"));
}

/// Migration 37: the nullable `mcp_servers` column of agents; an agent from before reads it as no
/// servers, and one written after keeps what it was given, `fogon` never among them.
#[tokio::test]
async fn migration_37_adds_the_agent_mcp_servers_and_old_agents_read_none() {
    use fogon_core::work::application::WorkStore;
    use fogon_core::work::domain::{McpServer, McpTransport, SecretName};
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v36 = SqliteStateStore::open_with(&path, &migrations()[..36])
            .await
            .expect("open v36");
        drop(v36);
        let mut conn = raw(&path).await;
        sqlx::query("INSERT INTO workspaces (name, created_at) VALUES ('default', 1) ON CONFLICT DO NOTHING")
            .execute(&mut conn)
            .await
            .expect("workspace");
        sqlx::query(
            "INSERT INTO work_agents (workspace, name, instructions, provider, retry_lost, skills, talk_enabled, created_at, updated_at) VALUES ('default', 'dev', '', 'claude-code', 0, '', 0, 1, 1)",
        )
        .execute(&mut conn)
        .await
        .expect("agent");
    }
    let store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let default = fogon_core::work::domain::WorkspaceName::default();
    let name = fogon_core::work::domain::AgentName::new("dev").expect("name");
    let mut agent = store
        .agent(&default, &name)
        .await
        .expect("read")
        .expect("kept");
    assert_eq!(agent.mcp_servers.len(), 0);
    let server = McpServer {
        name: "acme".to_owned(),
        transport: McpTransport::Stdio {
            command: "npx".to_owned(),
            args: vec!["-y".to_owned()],
            install: Some("npm i -g acme".to_owned()),
        },
        secrets: vec![SecretName::new("ACME_TOKEN").expect("name")],
        tools: vec!["search".to_owned()],
    };
    agent.mcp_servers = vec![server.clone()];
    store.put_agent(&agent).await.expect("write");
    let again = store
        .agent(&default, &name)
        .await
        .expect("read")
        .expect("there");
    assert_eq!(again.mcp_servers, vec![server]);
    agent.mcp_servers.clear();
    store.put_agent(&agent).await.expect("clear");
    let cleared = store
        .agent(&default, &name)
        .await
        .expect("read")
        .expect("there");
    assert_eq!(cleared.mcp_servers.len(), 0);
}

/// Migration 39: workspace tickets (S5, T7.1). A workspace and a project ticket from before keep
/// every value: the workspace has no ticket prefix and no tickets, the ticket has no parent; then a
/// prefix, a workspace ticket with its own key and a child link work.
#[tokio::test]
#[allow(clippy::too_many_lines, clippy::assert_is_empty)]
async fn migration_39_adds_workspace_tickets_and_keeps_what_was_there() {
    use fogon_core::work::application::{Changes, NewWorkspaceTicket, ParentLink, WorkStore};
    use fogon_core::work::domain::{
        KeyPrefix, Origin, TicketDraft, TicketId, TicketKey, TicketStatus, WorkspaceName,
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v38 = SqliteStateStore::open_with(&path, &migrations()[..38])
            .await
            .expect("open v38");
        drop(v38);
        let mut conn = raw(&path).await;
        for statement in [
            "INSERT INTO workspaces (name, created_at) VALUES ('default', 1) ON CONFLICT DO NOTHING",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) VALUES ('site', 'SITE', 1, 'claude-code', 0, 1, 'default')",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) VALUES ('t1', 'site', 1, 'SITE-1', 'old', '', 'backlog', 'cli', 0, 1, 1, 0)",
        ] {
            sqlx::query(statement)
                .execute(&mut conn)
                .await
                .expect("seed");
        }
    }
    let store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let default = WorkspaceName::default();
    assert_eq!(
        store
            .workspace(&default)
            .await
            .expect("read")
            .expect("kept")
            .key_prefix,
        None
    );
    let old = store
        .ticket_by_key(&"SITE-1".parse::<TicketKey>().expect("key"))
        .await
        .expect("read")
        .expect("kept");
    assert_eq!(old.title, "old");
    assert_eq!(old.parent, None);
    assert!(
        store
            .workspace_tickets(&default, 10)
            .await
            .expect("none")
            .is_empty()
    );
    store
        .set_workspace_key_prefix(&default, Some(&KeyPrefix::new("ACME").expect("prefix")))
        .await
        .expect("prefix");
    let made = store
        .commit(Changes {
            new_workspace_tickets: vec![NewWorkspaceTicket {
                id: TicketId::new("w1"),
                workspace: default.clone(),
                draft: TicketDraft {
                    title: "epic".to_owned(),
                    description: String::new(),
                    origin: Origin::Cli,
                    status: TicketStatus::Backlog,
                },
                conversation: None,
                creation: None,
                created_at: 5,
            }],
            parents: vec![ParentLink {
                child: TicketId::new("t1"),
                parent: TicketId::new("w1"),
            }],
            ..Changes::default()
        })
        .await
        .expect("commit");
    assert_eq!(made.workspace_tickets[0].key.to_string(), "ACME-1");
    let children = store
        .children_of(&made.workspace_tickets[0].key)
        .await
        .expect("children");
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].key.to_string(), "SITE-1");
}

/// Migration 40: agents may create tickets (T7.2, D160). An agent and the tickets from before read
/// as none (no `can_create`, no creator, depth 0); one written after keeps the creator and the run,
/// and the store counts what a run made, tickets of projects and of workspaces together.
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn migration_40_adds_agent_ticket_creation_and_old_rows_read_none() {
    use fogon_core::work::application::{Changes, NewTicket, NewWorkspaceTicket, WorkStore};
    use fogon_core::work::domain::{
        AgentName, CanCreate, Creation, KeyPrefix, Origin, RunId, TicketDraft, TicketId,
        TicketStatus, WorkspaceName,
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v39 = SqliteStateStore::open_with(&path, &migrations()[..39])
            .await
            .expect("open v39");
        drop(v39);
        let mut conn = raw(&path).await;
        for statement in [
            "INSERT INTO workspaces (name, created_at) VALUES ('default', 1) ON CONFLICT DO NOTHING",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) VALUES ('site', 'SITE', 1, 'claude-code', 0, 1, 'default')",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) VALUES ('t1', 'site', 1, 'SITE-1', 'old', '', 'backlog', 'cli', 0, 1, 1, 0)",
            "INSERT INTO work_agents (workspace, name, instructions, provider, retry_lost, skills, talk_enabled, created_at, updated_at) VALUES ('default', 'dev', '', 'claude-code', 0, '', 0, 1, 1)",
        ] {
            sqlx::query(statement)
                .execute(&mut conn)
                .await
                .expect("seed");
        }
    }
    let store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let default = WorkspaceName::default();
    let name = AgentName::new("dev").expect("name");
    let mut agent = store
        .agent(&default, &name)
        .await
        .expect("read")
        .expect("kept");
    assert_eq!(agent.can_create, None);
    agent.can_create = Some(CanCreate::Workspace);
    store.put_agent(&agent).await.expect("write");
    assert_eq!(
        store
            .agent(&default, &name)
            .await
            .expect("read")
            .expect("there")
            .can_create,
        Some(CanCreate::Workspace)
    );
    let old = store
        .ticket_by_key(&"SITE-1".parse().expect("key"))
        .await
        .expect("read")
        .expect("kept");
    assert_eq!(old.creation, None);
    assert_eq!(old.chain_depth(), 0);

    store
        .set_workspace_key_prefix(&default, Some(&KeyPrefix::new("ACME").expect("prefix")))
        .await
        .expect("prefix");
    let creation = |depth| {
        Some(Creation {
            agent: name.clone(),
            run: RunId::new("r1"),
            depth,
        })
    };
    let draft = |title: &str| TicketDraft {
        title: title.to_owned(),
        description: String::new(),
        origin: Origin::Agent,
        status: TicketStatus::Todo,
    };
    let made = store
        .commit(Changes {
            new_tickets: vec![NewTicket {
                id: TicketId::new("t2"),
                project: "site".to_owned(),
                draft: draft("child"),
                agent: None,
                conversation: None,
                creation: creation(2),
                created_at: 5,
            }],
            new_workspace_tickets: vec![NewWorkspaceTicket {
                id: TicketId::new("w1"),
                workspace: default.clone(),
                draft: draft("epic"),
                conversation: None,
                creation: creation(1),
                created_at: 5,
            }],
            ..Changes::default()
        })
        .await
        .expect("commit");
    assert_eq!(made.tickets[0].creation, creation(2));
    assert_eq!(made.workspace_tickets[0].creation, creation(1));
    assert_eq!(made.tickets[0].origin, Origin::Agent);
    let again = store
        .ticket_by_key(&made.tickets[0].key)
        .await
        .expect("read")
        .expect("there");
    assert_eq!(again.creation, creation(2));
    assert_eq!(
        store
            .tickets_created_by_run(&RunId::new("r1"))
            .await
            .expect("count"),
        2
    );
    assert_eq!(
        store
            .tickets_created_by_run(&RunId::new("r2"))
            .await
            .expect("count"),
        0
    );
}

/// Migration 41: the triggers of agents (S13, T8.1). What was there stays, the workspace has no
/// trigger, and a trigger can be written and read back.
#[tokio::test]
#[allow(clippy::assert_is_empty)]
async fn migration_41_adds_triggers_and_keeps_what_was_there() {
    use fogon_core::work::application::{TriggerStore, WorkStore};
    use fogon_core::work::domain::{
        AgentName, KeyPrefix, TicketKey, Trigger, TriggerName, TriggerSource, WorkspaceName,
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let path = db_path(&dir);
    {
        let v40 = SqliteStateStore::open_with(&path, &migrations()[..40])
            .await
            .expect("open v40");
        drop(v40);
        let mut conn = raw(&path).await;
        for statement in [
            "INSERT INTO workspaces (name, created_at) VALUES ('default', 1) ON CONFLICT DO NOTHING",
            "INSERT INTO work_projects (name, key_prefix, max_concurrent_runs, provider, retry_lost, next_number, workspace) VALUES ('site', 'SITE', 1, 'claude-code', 0, 1, 'default')",
            "INSERT INTO work_tickets (id, project, number, key, title, description, status, origin, consumed_messages, created_at, updated_at, rev) VALUES ('t1', 'site', 1, 'SITE-1', 'old', '', 'backlog', 'cli', 0, 1, 1, 0)",
        ] {
            sqlx::query(statement)
                .execute(&mut conn)
                .await
                .expect("seed");
        }
    }
    let store = crate::SqliteWorkStore::open(&path).await.expect("migrate");
    assert_eq!(
        versions(&path).await.last(),
        Some(&(41, "add_triggers".into()))
    );
    let kept = store
        .ticket_by_key(&TicketKey::new(KeyPrefix::new("SITE").expect("prefix"), 1).expect("key"))
        .await
        .expect("read")
        .expect("kept");
    assert_eq!(kept.title, "old");
    let default = WorkspaceName::default();
    assert!(store.triggers(&default).await.expect("list").is_empty());
    let trigger = Trigger::new(
        default.clone(),
        TriggerName::new("issues").expect("name"),
        TriggerSource::Github,
        AgentName::new("dev").expect("agent"),
        "site",
        &["acme/site".to_owned()],
        &["issues".to_owned()],
        "",
        "",
        1,
    )
    .expect("trigger");
    store.put_trigger(&trigger).await.expect("write");
    assert_eq!(
        store
            .trigger(&default, &trigger.name)
            .await
            .expect("read")
            .expect("written"),
        trigger
    );
}
