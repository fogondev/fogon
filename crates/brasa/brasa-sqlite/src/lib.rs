//! # brasa-sqlite
//!
//! The SQLite storage of [Brasa](brasa_core): one `memory.db` file in WAL mode.
//!
//! | Table | Holds | Read by agents |
//! |---|---|---|
//! | `entries` (+ `entries_fts`) | live memory, indexed for full-text search | yes |
//! | `archive` | dead entries, with the reason and the date | never |
//! | `events` | the append-only log of every change | no |
//! | `quarantine` | contradictions and other candidates kept out | no |
//!
//! The file is created with mode `0600` and its directory with `0700`: memory can hold what a
//! team learned about private code. [`SqliteStore::backup`] writes consistent copies while the
//! store is in use.
//!
//! ```no_run
//! # async fn demo() -> Result<(), brasa_core::application::ports::StoreError> {
//! use brasa_sqlite::SqliteStore;
//!
//! let store = SqliteStore::open(std::path::Path::new("/tmp/brasa/memory.db")).await?;
//! # Ok(()) }
//! ```

mod backup;
mod rows;
mod schema;
mod store;

pub use store::{EntryRow, SqliteStore};
