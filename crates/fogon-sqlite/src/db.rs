//! Helpers to run `sea-query` statements through the `sqlx` SQLite driver.

use fogon_core::factory::application::StateError;
use fogon_core::shared::domain::quote;
use sea_query::SqliteQueryBuilder;
use sea_query_sqlx::SqlxBinder;
use sqlx::sqlite::SqliteRow;
use sqlx::{AssertSqlSafe, Row, SqliteConnection};

/// A driver failure, as one escaped and truncated line.
pub(crate) fn driver_error(error: &sqlx::Error) -> StateError {
    StateError::Unavailable(quote(&error.to_string()))
}

/// Runs a statement and returns the number of rows it changed. Values are bound parameters.
pub(crate) async fn exec(
    conn: &mut SqliteConnection,
    statement: &impl SqlxBinder,
) -> Result<u64, StateError> {
    let (sql, values) = statement.build_sqlx(SqliteQueryBuilder);
    sqlx::query_with(AssertSqlSafe(sql), values)
        .execute(&mut *conn)
        .await
        .map(|done| done.rows_affected())
        .map_err(|e| driver_error(&e))
}

/// Runs a query and returns its rows.
pub(crate) async fn fetch(
    conn: &mut SqliteConnection,
    statement: &impl SqlxBinder,
) -> Result<Vec<SqliteRow>, StateError> {
    let (sql, values) = statement.build_sqlx(SqliteQueryBuilder);
    sqlx::query_with(AssertSqlSafe(sql), values)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| driver_error(&e))
}

/// Reads a column that must be there; a failure means the row does not look like the schema.
pub(crate) fn text(row: &SqliteRow, column: &str) -> Result<String, StateError> {
    row.try_get::<String, _>(column)
        .map_err(|e| StateError::Corrupt(quote(&e.to_string())))
}

/// Reads a nullable text column.
pub(crate) fn opt_text(row: &SqliteRow, column: &str) -> Result<Option<String>, StateError> {
    row.try_get::<Option<String>, _>(column)
        .map_err(|e| StateError::Corrupt(quote(&e.to_string())))
}

/// Reads an integer column.
pub(crate) fn int(row: &SqliteRow, column: &str) -> Result<i64, StateError> {
    row.try_get::<i64, _>(column)
        .map_err(|e| StateError::Corrupt(quote(&e.to_string())))
}

/// Reads a nullable integer column.
pub(crate) fn opt_int(row: &SqliteRow, column: &str) -> Result<Option<i64>, StateError> {
    row.try_get::<Option<i64>, _>(column)
        .map_err(|e| StateError::Corrupt(quote(&e.to_string())))
}
