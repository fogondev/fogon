//! The schema of `memory.db` and its migrations.
//!
//! Each migration is a list of statements applied in one transaction; `PRAGMA user_version`
//! holds how many have been applied. A database written by a newer Brasa is refused.

/// Migrations in order. Never edit one that has shipped: add the next.
pub(crate) const MIGRATIONS: &[&[&str]] = &[
    &[
        // Counters that never go back, for identities that are never reused.
        "CREATE TABLE counters (name TEXT PRIMARY KEY, value INTEGER NOT NULL) STRICT",
        "INSERT INTO counters (name, value) VALUES ('entry', 0)",
        // Live memory: the only table agents read, through the store.
        "CREATE TABLE entries (
        seq INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        space TEXT NOT NULL,
        profile TEXT NOT NULL,
        tier TEXT NOT NULL CHECK (tier IN ('working', 'episodic', 'semantic')),
        text TEXT NOT NULL,
        agent TEXT,
        task TEXT,
        tainted INTEGER NOT NULL CHECK (tainted IN (0, 1)),
        evidence TEXT NOT NULL,
        supersedes TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        valid_until INTEGER,
        pinned INTEGER NOT NULL CHECK (pinned IN (0, 1)),
        contradictions INTEGER NOT NULL CHECK (contradictions >= 0)
    ) STRICT",
        "CREATE INDEX entries_scope ON entries (space, profile, tier)",
        "CREATE INDEX entries_task ON entries (space, task)",
        // Full-text index over live entries. Trigrams match any part of a word, in any language.
        "CREATE VIRTUAL TABLE entries_fts USING fts5 (
        text, content = 'entries', content_rowid = 'seq', tokenize = 'trigram'
    )",
        "CREATE TRIGGER entries_ai AFTER INSERT ON entries BEGIN
        INSERT INTO entries_fts (rowid, text) VALUES (new.seq, new.text);
    END",
        "CREATE TRIGGER entries_ad AFTER DELETE ON entries BEGIN
        INSERT INTO entries_fts (entries_fts, rowid, text) VALUES ('delete', old.seq, old.text);
    END",
        "CREATE TRIGGER entries_au AFTER UPDATE OF text ON entries BEGIN
        INSERT INTO entries_fts (entries_fts, rowid, text) VALUES ('delete', old.seq, old.text);
        INSERT INTO entries_fts (rowid, text) VALUES (new.seq, new.text);
    END",
        // Dead entries: kept for history and the person's view, never read by agents.
        "CREATE TABLE archive (
        seq INTEGER PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        space TEXT NOT NULL,
        profile TEXT NOT NULL,
        tier TEXT NOT NULL,
        text TEXT NOT NULL,
        agent TEXT,
        task TEXT,
        tainted INTEGER NOT NULL,
        evidence TEXT NOT NULL,
        supersedes TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        valid_until INTEGER,
        pinned INTEGER NOT NULL,
        contradictions INTEGER NOT NULL,
        reason TEXT NOT NULL,
        archived_at INTEGER NOT NULL
    ) STRICT",
        "CREATE INDEX archive_scope ON archive (space, profile)",
        // The append-only event log.
        "CREATE TABLE events (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        space TEXT NOT NULL,
        kind TEXT NOT NULL,
        entry TEXT,
        task TEXT,
        actor TEXT NOT NULL,
        detail TEXT NOT NULL,
        at INTEGER NOT NULL
    ) STRICT",
        "CREATE INDEX events_entry ON events (space, entry)",
        "CREATE INDEX events_task ON events (space, task)",
        "CREATE TRIGGER events_no_update BEFORE UPDATE ON events BEGIN
        SELECT RAISE (ABORT, 'the event log is append-only');
    END",
        "CREATE TRIGGER events_no_delete BEFORE DELETE ON events BEGIN
        SELECT RAISE (ABORT, 'the event log is append-only');
    END",
        // Candidates kept out of memory.
        "CREATE TABLE quarantine (
        seq INTEGER PRIMARY KEY,
        space TEXT NOT NULL,
        profile TEXT NOT NULL,
        text TEXT NOT NULL,
        task TEXT,
        about TEXT,
        evidence TEXT NOT NULL,
        reason TEXT NOT NULL,
        at INTEGER NOT NULL
    ) STRICT",
        "CREATE INDEX quarantine_space ON quarantine (space)",
    ],
    // D146: a space is `<workspace>/<project>`. The spaces from before workspaces had no `/` and
    // belong to the `default` workspace. Every table with a space column moves in this one
    // transaction; the event log is append-only, so its guard triggers step aside while its
    // rows get the new name (the rows keep their order and content apart from the space).
    &[
        "DROP TRIGGER events_no_update",
        "UPDATE entries SET space = 'default/' || space WHERE instr(space, '/') = 0",
        "UPDATE archive SET space = 'default/' || space WHERE instr(space, '/') = 0",
        "UPDATE events SET space = 'default/' || space WHERE instr(space, '/') = 0",
        "UPDATE quarantine SET space = 'default/' || space WHERE instr(space, '/') = 0",
        "CREATE TRIGGER events_no_update BEFORE UPDATE ON events BEGIN
        SELECT RAISE (ABORT, 'the event log is append-only');
    END",
    ],
    // D146: what an agent proposes for an agent space waits here until a person decides. It is
    // not memory: no tier, no search index, nothing an agent reads.
    &[
        "CREATE TABLE IF NOT EXISTS proposals (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        space TEXT NOT NULL,
        profile TEXT NOT NULL,
        agent TEXT NOT NULL,
        task TEXT,
        text TEXT NOT NULL,
        at INTEGER NOT NULL
    ) STRICT",
        "CREATE INDEX IF NOT EXISTS proposals_space ON proposals (space)",
    ],
];

/// The schema version this build writes.
pub(crate) fn current_version() -> i64 {
    i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX)
}
