//! The in-memory FTS5 index over the items of one role (ADR 0008).

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, Row, SqliteConnection};

/// One searchable item.
pub(crate) struct Item {
    pub(crate) reference: String,
    pub(crate) scope: &'static str,
    pub(crate) title: String,
    pub(crate) text: String,
}

/// An in-memory SQLite database with one FTS5 table.
pub(crate) struct Index {
    conn: SqliteConnection,
}

const CREATE: &str = "CREATE VIRTUAL TABLE items USING fts5(\
    ref UNINDEXED, scope UNINDEXED, title, text, \
    tokenize = 'porter unicode61 remove_diacritics 2')";
const INSERT: &str = "INSERT INTO items (ref, scope, title, text) VALUES (?1, ?2, ?3, ?4)";
const SEARCH: &str = "SELECT ref FROM items WHERE items MATCH ?1 AND scope IN (?2, ?3) \
    ORDER BY bm25(items, 0, 0, 5.0, 1.0) LIMIT ?4";

impl Index {
    /// Build a fresh index holding `items`.
    pub(crate) async fn build(items: &[Item]) -> Result<Self, sqlx::Error> {
        let mut conn = SqliteConnectOptions::new()
            .in_memory(true)
            .disable_statement_logging()
            .connect()
            .await?;
        sqlx::query(CREATE).execute(&mut conn).await?;
        let mut tx = conn.begin().await?;
        for item in items {
            sqlx::query(INSERT)
                .bind(&item.reference)
                .bind(item.scope)
                .bind(&item.title)
                .bind(&item.text)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Self { conn })
    }

    /// Refs of the best matches of `words`, best first, in the given scopes.
    pub(crate) async fn search(
        &mut self,
        words: &[String],
        scopes: [&str; 2],
        limit: usize,
    ) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query(SEARCH)
            .bind(match_expression(words))
            .bind(scopes[0])
            .bind(scopes[1])
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut self.conn)
            .await?;
        rows.iter().map(|row| row.try_get("ref")).collect()
    }
}

/// The words of a query: runs of Unicode letters and digits.
pub(crate) fn words(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `"word" OR "word"`: every word quoted, inner quotes doubled, so no input is syntax.
fn match_expression(words: &[String]) -> String {
    words
        .iter()
        .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_runs_of_letters_and_digits() {
        assert_eq!(words("a \"b\" OR c*"), ["a", "b", "OR", "c"]);
        assert_eq!(words("migración-v2"), ["migración", "v2"]);
        assert_eq!(words("'; -- ()"), Vec::<String>::new());
    }

    #[test]
    fn quoting_doubles_inner_quotes() {
        assert_eq!(
            match_expression(&["a".into(), "b\"c".into()]),
            "\"a\" OR \"b\"\"c\""
        );
    }
}
