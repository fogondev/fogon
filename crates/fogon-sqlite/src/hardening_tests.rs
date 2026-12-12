//! Tests of what the port cannot observe: the pragma on the pool and the pure classifier (FOGO-21).

use sqlx::Row;

use crate::inspect::{Class, SchemaRow, classify};
use crate::migrations::{known_names, migrations};
use crate::store::SqliteStateStore;

fn row(kind: &str, name: &str, sql: Option<&str>) -> SchemaRow {
    SchemaRow {
        kind: kind.into(),
        name: name.into(),
        sql: sql.map(Into::into),
    }
}

fn known() -> Vec<String> {
    known_names(&migrations())
}

/// The rows a fresh Fogón file has, with the names in `case`.
fn fogon_rows(upper: bool) -> Vec<SchemaRow> {
    let fix = |s: &str| {
        if upper {
            s.to_ascii_uppercase()
        } else {
            s.to_string()
        }
    };
    let mut rows = vec![
        row(
            "table",
            &fix("schema_migrations"),
            Some("CREATE TABLE schema_migrations (version integer, name text, applied_at integer)"),
        ),
        row("index", "sqlite_autoindex_schema_migrations_1", None),
    ];
    for name in known() {
        if name != "schema_migrations" && name != "idx_schema_migrations_version" {
            let is_index = name.starts_with("idx_");
            rows.push(row(
                if is_index { "index" } else { "table" },
                &fix(&name),
                Some(if is_index {
                    "CREATE INDEX x ON y (z)"
                } else {
                    "CREATE TABLE t (a)"
                }),
            ));
        }
    }
    rows
}

fn without_migrations(rows: Vec<SchemaRow>) -> Vec<SchemaRow> {
    rows.into_iter()
        .filter(|r| !r.name.eq_ignore_ascii_case("schema_migrations"))
        .collect()
}

#[tokio::test]
async fn ac1_every_connection_has_trusted_schema_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = SqliteStateStore::open(&dir.path().join("state.db"))
        .await
        .expect("open");
    let mut conn = store.pool().acquire().await.expect("acquire");
    let value: i64 = sqlx::query("PRAGMA trusted_schema")
        .fetch_one(&mut *conn)
        .await
        .expect("pragma")
        .get(0);
    assert_eq!(value, 0);
}

#[test]
fn ac5_the_classifier_fails_closed_on_anything_but_plain_tables_and_indexes() {
    let extras = [
        row("trigger", "x", Some("CREATE TRIGGER x ...")),
        row("TRIGGER", "x", Some("CREATE TRIGGER x ...")),
        row("View", "x", Some("CREATE VIEW x AS SELECT 1")),
        row("trigger", "sqlite_x", Some("CREATE TRIGGER sqlite_x ...")),
        row("view", "SQLITE_x", Some("CREATE VIEW SQLITE_x AS SELECT 1")),
        row("weird", "x", None),
        row("table", "x", Some("CREATE VIRTUAL TABLE x USING fts5(a)")),
        row(
            "table",
            "sqlite_x",
            Some("create virtual table sqlite_x ..."),
        ),
        row("table", "x", None),
        row("undecodable", "", None),
    ];
    for extra in extras {
        let mut rows = fogon_rows(false);
        rows.push(extra.clone());
        assert_eq!(classify(&rows, &known()), Class::Tampered, "{extra:?}");
        let mut rows = without_migrations(fogon_rows(false));
        rows.push(extra.clone());
        assert_eq!(classify(&rows, &known()), Class::Foreign, "{extra:?}");
    }
}

#[test]
fn ac5_internal_rows_alone_are_empty_and_case_does_not_matter() {
    assert_eq!(classify(&[], &known()), Class::Open);
    let internal = [
        row(
            "table",
            "sqlite_sequence",
            Some("CREATE TABLE sqlite_sequence(name,seq)"),
        ),
        row("index", "sqlite_autoindex_runtimes_1", None),
    ];
    assert_eq!(classify(&internal, &known()), Class::Open);
    assert_eq!(classify(&fogon_rows(false), &known()), Class::Open);
    assert_eq!(classify(&fogon_rows(true), &known()), Class::Open);

    let mut rows = fogon_rows(false);
    rows.push(row("table", "users", Some("CREATE TABLE users (id)")));
    assert_eq!(classify(&rows, &known()), Class::Foreign);
    let mut rows = fogon_rows(false);
    rows.push(row(
        "index",
        "idx_users",
        Some("CREATE INDEX idx_users ON users (id)"),
    ));
    assert_eq!(classify(&rows, &known()), Class::Foreign);
}

#[test]
fn the_known_names_cover_every_object_of_migration_1() {
    let names = known();
    for name in [
        "schema_migrations",
        "idx_schema_migrations_version",
        "runtimes",
        "idx_runtimes_scope_name",
        "agents",
        "idx_agents_scope_name",
        "projects",
        "idx_projects_scope_name",
        "project_members",
        "sync_runs",
        "idx_sync_runs_scope_started_at",
        "sync_changes",
    ] {
        assert!(names.iter().any(|n| n == name), "{name} is not known");
    }
    // Every statement of migration 1 yields a name: none is silently skipped.
    let count: usize = migrations().iter().map(|m| m.statements.len()).sum();
    // Plus the runner's two; minus the `ALTER TABLE` ones and drops (migrations 4, 5, 11, 14, 16, 17, 22, 23, 24, 25, 26, 27, 29, 32, 33, 34, 35, 36, 37, 38, 39 and 40), the code
    // steps of 26, 27 and 35 and the copy of migration 19, which create no object.
    assert_eq!(names.len(), count - 81);
}
