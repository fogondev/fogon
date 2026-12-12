//! [`SqliteStore`]: opening `memory.db` and the [`MemoryStore`] implementation.

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use brasa_core::application::ports::{
    EventQuery, MemoryStore, NewProposal, Proposal, Quarantined, Query, StoreError,
};
use brasa_core::domain::{
    AgentId, ArchiveReason, Archived, Entry, EntryId, Event, NewEntry, NewEvent, ProfileId,
    SpaceId, TaskId, Tier, Timestamp,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
// Every `AssertSqlSafe` below wraps SQL built only from constants of this crate and numbers it
// computed; values always go through binds.
use sqlx::{AssertSqlSafe, ConnectOptions, QueryBuilder, Row, Sqlite};

use crate::rows::{self, ENTRY_COLUMNS, db, to_json};
use crate::schema::{MIGRATIONS, current_version};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a read-only open waits for a writer.
const READ_ONLY_BUSY_TIMEOUT: Duration = Duration::from_secs(1);

/// One live entry as the person's view of memory reads it: cut text, no other column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    /// The entry id.
    pub id: String,
    /// The text, cut by the query.
    pub text: String,
    /// The agent that wrote it, cut by the query.
    pub agent: Option<String>,
    /// The task it was written for, cut by the query.
    pub task: Option<String>,
    /// When it was written, in Unix seconds.
    pub created_at: i64,
}

/// Brasa's memory in a SQLite database.
#[derive(Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    /// Open the database at `path`, creating the file (`0600`) and its directory (`0700`) when
    /// missing, and apply the migrations it lacks.
    ///
    /// # Errors
    /// When the file cannot be created or opened, is not a SQLite database, or was written by a
    /// newer Brasa.
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        prepare_file(path)?;
        let options = SqliteConnectOptions::new()
            .filename(path)
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(BUSY_TIMEOUT);
        Self::connect(options).await
    }

    /// Open an existing database for reading only: never created, never migrated, never written.
    /// When no `-wal` file exists the database is opened `immutable`, so SQLite creates neither
    /// `-wal` nor `-shm` next to it; when one exists the open uses it as it is.
    ///
    /// # Errors
    /// When the file is missing or cannot be read, is not a SQLite database, or its schema
    /// version is not exactly the one this build knows (older or newer).
    pub async fn open_read_only(path: &Path) -> Result<Self, StoreError> {
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .create_if_missing(false)
            .immutable(!Path::new(&wal).exists())
            .pragma("trusted_schema", "OFF")
            .busy_timeout(READ_ONLY_BUSY_TIMEOUT);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.disable_statement_logging())
            .await
            .map_err(|e| db(&e))?;
        let store = Self { pool };
        let applied = store.schema_version().await?;
        let known = current_version();
        if applied != known {
            return Err(StoreError(format!(
                "memory.db has schema version {applied}, this Brasa knows {known}"
            )));
        }
        Ok(store)
    }

    /// The live entries of `profile` in one tier, newest first, at most `max`, each text cut to
    /// `text_chars` characters and each agent and task to `id_chars` in the query itself, so a
    /// huge entry is never loaded whole.
    ///
    /// # Errors
    /// A storage error.
    pub async fn recent_entries(
        &self,
        (space, profile): (&SpaceId, &ProfileId),
        tier: Tier,
        max: usize,
        (text_chars, id_chars): (usize, usize),
    ) -> Result<Vec<EntryRow>, StoreError> {
        let found = sqlx::query(
            "SELECT id, substr(text, 1, ?) AS text, substr(agent, 1, ?) AS agent, \
             substr(task, 1, ?) AS task, created_at FROM entries \
             WHERE space = ? AND profile = ? AND tier = ? ORDER BY created_at DESC, seq DESC LIMIT ?",
        )
        .bind(limit(text_chars))
        .bind(limit(id_chars))
        .bind(limit(id_chars))
        .bind(space.as_str())
        .bind(profile.as_str())
        .bind(tier.as_str())
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        found
            .iter()
            .map(|row| {
                Ok(EntryRow {
                    id: row.try_get("id").map_err(|e| db(&e))?,
                    text: row.try_get("text").map_err(|e| db(&e))?,
                    agent: row.try_get("agent").map_err(|e| db(&e))?,
                    task: row.try_get("task").map_err(|e| db(&e))?,
                    created_at: row.try_get("created_at").map_err(|e| db(&e))?,
                })
            })
            .collect()
    }

    /// A private database in memory, gone when the store is dropped. For tests and short-lived
    /// hosts.
    ///
    /// # Errors
    /// When SQLite cannot start.
    pub async fn open_in_memory() -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF");
        Self::connect(options).await
    }

    async fn connect(options: SqliteConnectOptions) -> Result<Self, StoreError> {
        // One connection: writes are serialized, and an in-memory database stays one database.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.disable_statement_logging())
            .await
            .map_err(|e| db(&e))?;
        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    async fn migrate(&self) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(|e| db(&e))?;
        let applied: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| db(&e))?;
        let known = current_version();
        if applied > known {
            return Err(StoreError(format!(
                "memory.db has schema version {applied}, newer than this Brasa ({known}); update Brasa"
            )));
        }
        for (index, migration) in MIGRATIONS
            .iter()
            .enumerate()
            .skip(usize::try_from(applied).unwrap_or(0))
        {
            for statement in *migration {
                sqlx::query(AssertSqlSafe(*statement))
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| db(&e))?;
            }
            // PRAGMA takes no parameters; the value is a number this code produced.
            sqlx::query(AssertSqlSafe(format!(
                "PRAGMA user_version = {}",
                index + 1
            )))
            .execute(&mut *tx)
            .await
            .map_err(|e| db(&e))?;
        }
        tx.commit().await.map_err(|e| db(&e))
    }

    /// Close the connection, waiting until the database file is settled (a WAL checkpoint may
    /// write to it while the connection goes away).
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// The schema version of the open database.
    ///
    /// # Errors
    /// A storage error.
    pub async fn schema_version(&self) -> Result<i64, StoreError> {
        sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| db(&e))
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

/// Create the parent directory (`0700`) and the file (`0600`) when missing. Existing ones keep
/// their permissions.
fn prepare_file(path: &Path) -> Result<(), StoreError> {
    let fail = |e: std::io::Error| StoreError(format!("{}: {e}", path.display()));
    if path.is_dir() {
        return Err(StoreError(format!("{} is a directory", path.display())));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && !parent.exists()
    {
        crate::backup::create_private_dir(parent).map_err(fail)?;
    }
    if !path.exists() {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(fail(e)),
        }
    }
    Ok(())
}

/// The full-text expression for `text`: its words of three or more characters, each quoted (the
/// trigram index cannot match shorter ones), any of them matching. `None` when no word is long
/// enough.
fn match_expression(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[async_trait]
impl MemoryStore for SqliteStore {
    async fn insert(&self, new: NewEntry) -> Result<Entry, StoreError> {
        let mut tx = self.pool.begin().await.map_err(|e| db(&e))?;
        let next: i64 = sqlx::query_scalar(
            "UPDATE counters SET value = value + 1 WHERE name = 'entry' RETURNING value",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| db(&e))?;
        let id = EntryId::new(format!("e{next}")).map_err(|e| StoreError(e.to_string()))?;
        let entry = Entry::from_new(id, new);
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO entries ({ENTRY_COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )))
        .bind(entry.id.as_str())
        .bind(entry.space.as_str())
        .bind(entry.profile.as_str())
        .bind(entry.tier.as_str())
        .bind(&entry.text)
        .bind(entry.provenance.agent.as_ref().map(AgentId::as_str))
        .bind(entry.provenance.task.as_ref().map(TaskId::as_str))
        .bind(entry.provenance.tainted)
        .bind(to_json(&entry.evidence)?)
        .bind(to_json(&entry.supersedes)?)
        .bind(entry.created_at.unix())
        .bind(entry.updated_at.unix())
        .bind(entry.valid_until.map(Timestamp::unix))
        .bind(entry.pinned)
        .bind(i64::from(entry.contradictions))
        .execute(&mut *tx)
        .await
        .map_err(|e| db(&e))?;
        tx.commit().await.map_err(|e| db(&e))?;
        Ok(entry)
    }

    async fn get(&self, space: &SpaceId, id: &EntryId) -> Result<Option<Entry>, StoreError> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "SELECT {ENTRY_COLUMNS} FROM entries WHERE space = ? AND id = ?"
        )))
        .bind(space.as_str())
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        row.as_ref().map(rows::entry).transpose()
    }

    async fn find(&self, query: &Query) -> Result<Vec<Entry>, StoreError> {
        let search = match &query.text {
            Some(text) => match match_expression(text) {
                Some(expression) => Some(expression),
                None => return Ok(Vec::new()),
            },
            None => None,
        };
        let columns: Vec<String> = ENTRY_COLUMNS
            .split(", ")
            .map(|c| format!("e.{c}"))
            .collect();
        let mut sql: QueryBuilder<Sqlite> =
            QueryBuilder::new(format!("SELECT {} FROM entries e", columns.join(", ")));
        if search.is_some() {
            sql.push(" JOIN entries_fts f ON f.rowid = e.seq");
        }
        sql.push(" WHERE e.space = ")
            .push_bind(query.space.as_str());
        if let Some(profile) = &query.profile {
            sql.push(" AND e.profile = ").push_bind(profile.as_str());
        }
        if !query.tiers.is_empty() {
            sql.push(" AND e.tier IN (");
            let mut tiers = sql.separated(", ");
            for tier in &query.tiers {
                tiers.push_bind(tier.as_str());
            }
            sql.push(")");
        }
        if let Some(task) = &query.task {
            sql.push(" AND e.task = ").push_bind(task.as_str());
        }
        if let Some(expression) = search {
            sql.push(" AND entries_fts MATCH ").push_bind(expression);
            sql.push(" ORDER BY bm25(entries_fts), e.updated_at DESC, e.seq DESC");
        } else {
            sql.push(" ORDER BY e.updated_at DESC, e.seq DESC");
        }
        sql.push(" LIMIT ").push_bind(limit(query.limit));
        let found = sql
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(|e| db(&e))?;
        found.iter().map(rows::entry).collect()
    }

    async fn update(&self, entry: &Entry) -> Result<(), StoreError> {
        let done = sqlx::query(
            "UPDATE entries SET tier = ?, agent = ?, task = ?, tainted = ?, evidence = ?, supersedes = ?, \
             updated_at = ?, valid_until = ?, pinned = ?, contradictions = ? WHERE space = ? AND id = ?",
        )
        .bind(entry.tier.as_str())
        .bind(entry.provenance.agent.as_ref().map(AgentId::as_str))
        .bind(entry.provenance.task.as_ref().map(TaskId::as_str))
        .bind(entry.provenance.tainted)
        .bind(to_json(&entry.evidence)?)
        .bind(to_json(&entry.supersedes)?)
        .bind(entry.updated_at.unix())
        .bind(entry.valid_until.map(Timestamp::unix))
        .bind(entry.pinned)
        .bind(i64::from(entry.contradictions))
        .bind(entry.space.as_str())
        .bind(entry.id.as_str())
        .execute(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        if done.rows_affected() == 1 {
            Ok(())
        } else {
            Err(StoreError(format!("no live entry {}", entry.id)))
        }
    }

    async fn archive(
        &self,
        space: &SpaceId,
        id: &EntryId,
        reason: ArchiveReason,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(|e| db(&e))?;
        let copied = sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO archive ({ENTRY_COLUMNS}, reason, archived_at) \
             SELECT {ENTRY_COLUMNS}, ?, ? FROM entries WHERE space = ? AND id = ?"
        )))
        .bind(reason.as_str())
        .bind(at.unix())
        .bind(space.as_str())
        .bind(id.as_str())
        .execute(&mut *tx)
        .await
        .map_err(|e| db(&e))?;
        if copied.rows_affected() != 1 {
            return Err(StoreError(format!("no live entry {id}")));
        }
        sqlx::query("DELETE FROM entries WHERE space = ? AND id = ?")
            .bind(space.as_str())
            .bind(id.as_str())
            .execute(&mut *tx)
            .await
            .map_err(|e| db(&e))?;
        tx.commit().await.map_err(|e| db(&e))
    }

    async fn archived(
        &self,
        space: &SpaceId,
        profile: Option<&ProfileId>,
        max: usize,
    ) -> Result<Vec<Archived>, StoreError> {
        let found = sqlx::query(AssertSqlSafe(format!(
            "SELECT {ENTRY_COLUMNS}, reason, archived_at FROM archive \
             WHERE space = ? AND (? IS NULL OR profile = ?) ORDER BY archived_at DESC, seq DESC LIMIT ?"
        )))
        .bind(space.as_str())
        .bind(profile.map(ProfileId::as_str))
        .bind(profile.map(ProfileId::as_str))
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        found.iter().map(rows::archived).collect()
    }

    async fn record(&self, event: NewEvent) -> Result<i64, StoreError> {
        sqlx::query_scalar(
            "INSERT INTO events (space, kind, entry, task, actor, detail, at) VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING seq",
        )
        .bind(event.space.as_str())
        .bind(event.kind.as_str())
        .bind(event.entry.as_ref().map(EntryId::as_str))
        .bind(event.task.as_ref().map(TaskId::as_str))
        .bind(&event.actor)
        .bind(&event.detail)
        .bind(event.at.unix())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| db(&e))
    }

    async fn record_once(&self, event: NewEvent) -> Result<Option<i64>, StoreError> {
        // One statement: SQLite runs a write statement under the write lock from its first
        // step, so the check and the insert cannot interleave with another writer.
        sqlx::query_scalar(
            "INSERT INTO events (space, kind, entry, task, actor, detail, at) \
             SELECT ?, ?, ?, ?, ?, ?, ? WHERE NOT EXISTS (SELECT 1 FROM events \
             WHERE space = ? AND kind = ? AND task IS ? AND actor = ?) RETURNING seq",
        )
        .bind(event.space.as_str())
        .bind(event.kind.as_str())
        .bind(event.entry.as_ref().map(EntryId::as_str))
        .bind(event.task.as_ref().map(TaskId::as_str))
        .bind(&event.actor)
        .bind(&event.detail)
        .bind(event.at.unix())
        .bind(event.space.as_str())
        .bind(event.kind.as_str())
        .bind(event.task.as_ref().map(TaskId::as_str))
        .bind(&event.actor)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| db(&e))
    }

    async fn events(&self, query: &EventQuery) -> Result<Vec<Event>, StoreError> {
        let mut sql: QueryBuilder<Sqlite> = QueryBuilder::new(
            "SELECT seq, space, kind, entry, task, actor, detail, at FROM events WHERE space = ",
        );
        sql.push_bind(query.space.as_str());
        if let Some(entry) = &query.entry {
            sql.push(" AND entry = ").push_bind(entry.as_str());
        }
        if let Some(task) = &query.task {
            sql.push(" AND task = ").push_bind(task.as_str());
        }
        if !query.kinds.is_empty() {
            sql.push(" AND kind IN (");
            let mut kinds = sql.separated(", ");
            for kind in &query.kinds {
                kinds.push_bind(kind.as_str());
            }
            sql.push(")");
        }
        sql.push(" ORDER BY seq DESC LIMIT ")
            .push_bind(limit(query.limit));
        let found = sql
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(|e| db(&e))?;
        found.iter().map(rows::event).collect()
    }

    async fn quarantine(&self, candidate: Quarantined) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO quarantine (space, profile, text, task, about, evidence, reason, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(candidate.space.as_str())
        .bind(candidate.profile.as_str())
        .bind(&candidate.text)
        .bind(candidate.task.as_ref().map(TaskId::as_str))
        .bind(candidate.about.as_ref().map(EntryId::as_str))
        .bind(to_json(&candidate.evidence)?)
        .bind(&candidate.reason)
        .bind(candidate.at.unix())
        .execute(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        Ok(())
    }

    async fn quarantined(
        &self,
        space: &SpaceId,
        max: usize,
    ) -> Result<Vec<Quarantined>, StoreError> {
        let found = sqlx::query(
            "SELECT space, profile, text, task, about, evidence, reason, at FROM quarantine \
             WHERE space = ? ORDER BY seq DESC LIMIT ?",
        )
        .bind(space.as_str())
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        found.iter().map(rows::quarantined).collect()
    }

    async fn add_proposal(&self, proposal: NewProposal) -> Result<Proposal, StoreError> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO proposals (space, profile, agent, task, text, at) VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(proposal.space.as_str())
        .bind(proposal.profile.as_str())
        .bind(proposal.agent.as_str())
        .bind(proposal.task.as_ref().map(TaskId::as_str))
        .bind(&proposal.text)
        .bind(proposal.at.unix())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        Ok(Proposal { id, proposal })
    }

    async fn proposals(&self, space: &SpaceId, max: usize) -> Result<Vec<Proposal>, StoreError> {
        let found = sqlx::query(
            "SELECT id, space, profile, agent, task, text, at FROM proposals \
             WHERE space = ? ORDER BY id LIMIT ?",
        )
        .bind(space.as_str())
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        found.iter().map(rows::proposal).collect()
    }

    async fn take_proposal(
        &self,
        space: &SpaceId,
        id: i64,
    ) -> Result<Option<Proposal>, StoreError> {
        let taken = sqlx::query(
            "DELETE FROM proposals WHERE space = ? AND id = ? \
             RETURNING id, space, profile, agent, task, text, at",
        )
        .bind(space.as_str())
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| db(&e))?;
        taken.as_ref().map(rows::proposal).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::match_expression;

    #[test]
    fn search_words_are_quoted_and_short_ones_dropped() {
        assert_eq!(
            match_expression("fork PR tokens"),
            Some("\"fork\" OR \"tokens\"".into())
        );
        assert_eq!(
            match_expression("a\"b\"c NEAR(x y)"),
            Some("\"NEAR\"".into())
        );
        assert_eq!(match_expression("año"), Some("\"año\"".into()));
        assert_eq!(match_expression("a b"), None);
    }
}
