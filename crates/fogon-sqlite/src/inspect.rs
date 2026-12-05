//! Looks at a state file before Fogón writes to it (CISO findings S1 and S2).
//!
//! The file is untrusted: it may belong to another application or be planted. The inspection is
//! read-only, never `immutable` (that would ignore the `-wal` file) and sets no writing pragma.
//! What may be in the file is an allow list by type and by name, and anything else fails closed.

use std::path::Path;
use std::time::Duration;

use fogon_core::factory::application::StateError;
use fogon_core::shared::domain::quote;
use sea_query::{Query, SqliteQueryBuilder};
use sea_query_sqlx::SqlxBinder;
use sqlx::sqlite::{SqliteConnectOptions, SqliteRow};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Row, SqliteConnection};

use crate::db::{fetch, int, text};
use crate::migrations::{Migration, known_names, select_applied};
use crate::schema::SqliteSchema;

/// One row of `sqlite_schema`. A value that does not decode as text is kept as an unknown type,
/// so it can never count as plain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SchemaRow {
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) sql: Option<String>,
}

/// What the rows of a file say about it, before the applied migrations are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Nothing but `SQLite`'s own bookkeeping: a new file.
    Empty,
    /// Another application's file.
    Foreign,
    /// Has a trigger, a view or another object Fogón did not create.
    Tampered,
    /// Only plain tables and indexes, `schema_migrations` among them (lower-case names).
    Plain(Vec<String>),
}

/// The final verdict of the pure classification.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Class {
    /// Migrate it.
    Open,
    /// Another application's file.
    Foreign,
    /// Has objects Fogón did not create.
    Tampered,
}

fn is_plain(row: &SchemaRow) -> bool {
    match row.kind.as_str() {
        "index" => true,
        "table" => row.sql.as_deref().is_some_and(|sql| {
            sql.trim_start()
                .get(..12)
                .is_some_and(|head| head.eq_ignore_ascii_case("CREATE TABLE"))
        }),
        _ => false,
    }
}

/// Whether the declaration of a `schema_migrations` table names the three columns Fogón's runner
/// uses. `SQLite` can resolve a quoted name that is not a column to a string (a compile-time
/// compatibility quirk), so a failing `SELECT` alone does not prove the columns exist.
fn declares_bookkeeping_columns(row: &SchemaRow) -> bool {
    row.sql.as_deref().is_some_and(|sql| {
        let sql = sql.to_ascii_lowercase();
        ["version", "name", "applied_at"]
            .iter()
            .all(|column| sql.contains(column))
    })
}

fn is_internal(row: &SchemaRow) -> bool {
    row.name
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case("sqlite_"))
}

/// Steps 3a to 3d: the shape of the file.
pub(crate) fn shape(rows: &[SchemaRow]) -> Shape {
    let objects: Vec<&SchemaRow> = rows
        .iter()
        .filter(|row| !(is_plain(row) && is_internal(row)))
        .collect();
    if objects.is_empty() {
        return Shape::Empty;
    }
    let has_migrations = objects.iter().any(|row| {
        row.kind == "table"
            && row.name.eq_ignore_ascii_case("schema_migrations")
            && declares_bookkeeping_columns(row)
    });
    if !has_migrations {
        return Shape::Foreign;
    }
    if objects.iter().any(|row| !is_plain(row)) {
        return Shape::Tampered;
    }
    Shape::Plain(
        objects
            .iter()
            .map(|row| row.name.to_ascii_lowercase())
            .collect(),
    )
}

/// Step 3f: every name is one the migrations create.
pub(crate) fn all_known(names: &[String], known: &[String]) -> bool {
    names.iter().all(|name| known.contains(name))
}

/// The classification without the read of `schema_migrations` (step 3e), for the rows alone.
#[cfg(test)]
pub(crate) fn classify(rows: &[SchemaRow], known: &[String]) -> Class {
    match shape(rows) {
        Shape::Empty => Class::Open,
        Shape::Tampered => Class::Tampered,
        Shape::Plain(names) if all_known(&names, known) => Class::Open,
        Shape::Foreign | Shape::Plain(_) => Class::Foreign,
    }
}

fn row_of(row: &SqliteRow) -> SchemaRow {
    let kind = row.try_get::<String, _>("type");
    let name = row.try_get::<String, _>("name");
    let sql = row.try_get::<Option<String>, _>("sql");
    match (kind, name, sql) {
        (Ok(kind), Ok(name), Ok(sql)) => SchemaRow { kind, name, sql },
        _ => SchemaRow {
            kind: "undecodable".into(),
            name: String::new(),
            sql: None,
        },
    }
}

fn refusal(path: &Path, what: &str) -> StateError {
    StateError::Unavailable(format!("{}: {what}", quote(&path.display().to_string())))
}

fn foreign(path: &Path) -> StateError {
    refusal(
        path,
        "not a Fogón state database; check --state or FOGON_STATE_PATH",
    )
}

fn tampered(path: &Path) -> StateError {
    refusal(
        path,
        "the state database has a trigger, view or other object Fogón did not create; refusing to use it",
    )
}

fn unavailable(path: &Path, error: &sqlx::Error) -> StateError {
    StateError::Unavailable(format!(
        "{}: {}",
        quote(&path.display().to_string()),
        quote(&error.to_string())
    ))
}

/// Inspects the file read-only and fails when Fogón must not write to it.
pub(crate) async fn check(
    path: &Path,
    known: &[Migration],
    busy_timeout: Duration,
) -> Result<(), StateError> {
    let mut conn: SqliteConnection = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .create_if_missing(false)
        .busy_timeout(busy_timeout)
        .pragma("trusted_schema", "OFF")
        .connect()
        .await
        .map_err(|e| unavailable(path, &e))?;
    let result = check_open(&mut conn, path, known).await;
    // The connection only read; a failure to close it changes nothing.
    let _ = conn.close().await;
    result
}

async fn check_open(
    conn: &mut SqliteConnection,
    path: &Path,
    known: &[Migration],
) -> Result<(), StateError> {
    let select = Query::select()
        .columns([SqliteSchema::Type, SqliteSchema::Name, SqliteSchema::Sql])
        .from(SqliteSchema::Table)
        .take();
    let (sql, values) = select.build_sqlx(SqliteQueryBuilder);
    let rows = sqlx::query_with(AssertSqlSafe(sql), values)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| unavailable(path, &e))?;
    let rows: Vec<SchemaRow> = rows.iter().map(row_of).collect();

    let names = match shape(&rows) {
        Shape::Empty => return Ok(()),
        Shape::Foreign => return Err(foreign(path)),
        Shape::Tampered => return Err(tampered(path)),
        Shape::Plain(names) => names,
    };

    let Ok(applied) = fetch(conn, &select_applied()).await else {
        return Err(foreign(path));
    };
    let mut highest = 0;
    for row in &applied {
        match (int(row, "version"), text(row, "name")) {
            (Ok(version), Ok(_)) => highest = highest.max(version),
            _ => return Err(foreign(path)),
        }
    }
    let supported = known.last().map_or(0, |m| m.version);
    if highest > supported {
        return Err(StateError::NewerSchema {
            found: highest,
            supported,
        });
    }
    if !all_known(&names, &known_names(known)) {
        return Err(foreign(path));
    }
    Ok(())
}
