# FOGO-21: Harden the SQLite state (CISO findings S1–S3 of FOGO-19)

Status: ready for design review (revision 2, after the CISO's design review `.fogon/reviews/FOGO-21-design.md`:
D1 fixed; N1–N4 taken). No new ADR: the change uses only the accepted stack and the libraries of
`.fogon/adr/0004-sqlite-state-libraries.md` (accepted).
Contract: none. No HTTP endpoint is added or changed. The interface is the `StateStore` port of FOGO-19
(`crates/fogon-core/src/factory/application/state_store.rs`), which **does not change**.
Source: `.fogon/reviews/FOGO-19-security.md` (S1, S2, S3); threat model `.fogon/reviews/FOGO-19-design.md` (N2–N4).
New production dependencies: none. Quality gate changes: none.

## Problem

The CISO approved FOGO-19 with non-blocking findings about a misdirected or planted state file. They must be closed
before `fogon sync` wires `--state` / `FOGON_STATE_PATH` to users:

- **S1:** a planted database file can carry triggers and views that run SQL when Fogón writes.
- **S2:** `SqliteStateStore::open` migrates *any* valid SQLite file, so pointing `FOGON_STATE_PATH` at another
  application's database (a Rails `db/development.sqlite3`, for example) adds Fogón's tables to it.
- **S3:** SQL injection safety (threat T1) is verified only by reading the code; no test would fail if a refactor
  started building SQL from strings.

## Scope

All changes are inside `crates/fogon-sqlite` (source and tests). `fogon-core` does not change.

- S1: `trusted_schema = OFF` on every connection, **and** refuse a state file that contains any schema object other
  than a plain table or index (see "Why S1 needs more than the pragma").
- S2: inspect the file read-only before writing anything; open it only when it is empty or **exactly** a Fogón state
  database (every table and index is one this build's migrations create).
- S3: a contract test with SQL metacharacters through the port.

## Non-goals

- S4 (deferred write transactions under contention between the CLI and `fogond`): revisit when `fogond` writes.
- S5 (scanners in the CISO runtime): process, not code.
- New dependencies, new `StateError` variants, changes to the port, to `deny.toml` or to any quality gate.
- Repairing, cleaning or backing up a refused file. Fogón refuses and leaves it alone.
- Verifying the column definitions of Fogón's own tables (a planted file can still have a `runtimes` table with a
  different shape). That needs write access to the user's own file; reads already map bad values to `Corrupt`, and
  writes fail on a shape mismatch. Accepted residual, as in FOGO-19.

## Why S1 needs more than the pragma

`PRAGMA trusted_schema = OFF` only stops triggers, views, `CHECK` constraints, defaults and indexes from calling SQL
functions and virtual tables that are not marked innocuous. **A trigger made of plain SQL statements still fires**
(for example `AFTER INSERT ON runtimes BEGIN DELETE FROM projects; END`). So the pragma alone does not meet the goal
of the issue ("a planted database file cannot run SQL through triggers or views on Fogón's writes").

Fogón's schema has only plain tables and indexes (migration 1 creates nothing else), and so does SQLite's own internal
bookkeeping (`sqlite_sequence`, `sqlite_stat1`–`4`, `sqlite_autoindex_*`). So the inspection **allow-lists** what may
be in the file instead of looking for what may not:

- A row of `sqlite_schema` is *plain* only when its `type` is exactly `table` or `index` (byte-for-byte, lower
  case), and, for `table`, its `sql` (leading whitespace trimmed, ASCII case-insensitive) starts with `CREATE TABLE`
  (which excludes `CREATE VIRTUAL TABLE`). Anything else (`trigger`, `view`, `TRIGGER`, `View`, an unknown type, a
  virtual table, a `table` row with `NULL` sql) is *not plain*, **whatever its name**. Fail closed.
- Names are never trusted: a planted file can hold a row named `sqlite_…` written with `PRAGMA writable_schema`
  (SQLite only stops a *statement* from creating such a name, not a file from containing one). The `sqlite_` prefix
  exempts a row only when the row is plain (above).

Trade-off: a future migration that adds a trigger, a view or a virtual table must also extend this allow list, with a
test. No migration needs one today.

## Behavior

### Opening sequence of `SqliteStateStore::open` / `open_with`

1. `prepare_file(path)` as today (directory `0700`, file `0600`, created only when missing).
2. **Inspect** the file with a short-lived connection that cannot change it:
   - Options: same file, **`read_only(true)`**, `create_if_missing(false)`, `busy_timeout` as today,
     `trusted_schema = OFF`, **no `journal_mode` pragma** (switching to WAL rewrites the database header) and no other
     pragma that writes.
   - **Never `immutable(true)`**: it ignores the `-wal` file, so the inspection would miss objects (a planted trigger)
     that exist only in the WAL of a Fogón file (CISO N2).
   - `read_only(true)` also makes SQLite refuse a file with a hot `-journal` instead of rolling it back, which would
     modify a foreign file (CISO N3); that surfaces as `Unavailable`.
   - The Developer confirms that `sqlx` 0.9.1 `SqliteConnectOptions::new()` sets no writing pragma by default (it
     sets `foreign_keys`, which does not write; it leaves `journal_mode` unset unless asked) and says so in the PR
     (CISO N4). AC4 catches a regression.
   - If `read_only(true)` cannot open an existing Fogón file in WAL mode in a writable directory (AC10 would fail),
     the Developer stops and asks through the Chief of Staff instead of dropping `read_only`.
   - Reads, all built with `sea-query` (static identifiers; no SQL string literal in non-test code, as AC16 of FOGO-19
     requires): `SELECT type, name, sql FROM sqlite_schema`, and, only at step 3e, the existing `select_applied()`.
   - The connection is closed before step 4.
3. **Classify**, first match wins. "Known names" are `schema_migrations`, `idx_schema_migrations_version` and the
   name of every table and index created by the statements of the `known` migrations passed to `open_with`, derived
   from the `Migration` list itself (for example a `SchemaStatement::object_name()`), never a hand-kept list. All
   name comparisons are ASCII case-insensitive (SQLite identifiers are case-insensitive).

   | Step | Condition | Result |
   | --- | --- | --- |
   | 3a | Drop *internal* rows: plain rows whose name starts with `sqlite_`. Call the rest *objects*. | — |
   | 3b | No objects (new 0-byte file, or an SQLite database with nothing in it) | **Empty**: go to step 4 |
   | 3c | No object is a plain `table` named `schema_migrations` | **Foreign**: `Unavailable`, nothing written |
   | 3d | Some object is not plain | **Tampered**: `Unavailable`, nothing written |
   | 3e | `select_applied()` fails (the table lacks `version` or `name`, e.g. Rails' `schema_migrations(version)`), or a value does not read back | **Foreign** |
   | 3e | Highest applied version > the last `known` version | `NewerSchema` (as today), nothing written |
   | 3f | Some object's name is not a known name | **Foreign** |
   | 3g | Otherwise | **Fogón**: go to step 4 |

   3d comes before 3e so that `schema_migrations` is read only once the file is known to hold nothing but plain
   tables and indexes. A newer Fogón that added a trigger would be reported as Tampered rather than `NewerSchema`;
   either way nothing is written. A foreign file that happens to have a `schema_migrations(version, name)` table
   with a high version gets `NewerSchema`; the message is misleading but nothing is written.
   A file whose `schema_migrations` is empty but holds only known names (a Fogón file whose first migration was
   interrupted) is Fogón, as today.
4. Open the pool with today's options plus `.pragma("trusted_schema", "OFF")` (so every connection the pool ever
   opens has it), then run `migrate` as today: `SchemaMismatch` and the per-migration transactions behave as before.

A file that is not SQLite at all still fails in step 2 with `Unavailable`, as FOGO-19 AC7 requires.

The classification (3a–3d and 3f) is a pure function over the `(type, name, sql)` rows plus the known names, so it is
unit-tested without files; 3e is the only step that needs the connection.

### Error messages

Refusals use the existing `StateError::Unavailable(String)`, so the display is `state database unavailable: …`. The
text starts with the quoted path (as `unavailable()` does today, through `quote`) and then:

- Foreign: `not a Fogón state database; check --state or FOGON_STATE_PATH`
- Tampered: `the state database has a trigger, view or other object Fogón did not create; refusing to use it`

They never list the file's table, trigger or view names, types or SQL (untrusted text; threat T8). Exact wording may be
adjusted by the Developer, but each message must contain the phrases asserted in the acceptance criteria
(`not a Fogón state database`, `did not create`).

### Race note

Between inspection (step 2) and migration (step 4) another process could change the file. That needs local write
access to the user's own file and is accepted (same trust model as FOGO-19 T6). No locking is added for it.

## Acceptance criteria

Every test uses its own `tempfile::tempdir()` database. "Through the port" means `SqliteStateStore::open` plus the
`StateStore` methods. In-crate tests (`src/*_tests.rs`) are used where the port cannot observe the property (AC1,
AC5) or where FOGO-19 already tests `open_with` there (AC6c). Raw `sqlx` connections and raw SQL in tests are fine for
planting objects and checking the file afterwards. "Unchanged" means the bytes of the main database file are identical
before and after the failed `open` (read with `std::fs::read`).

S1:

- **AC1:** every connection of the store's pool has `trusted_schema` off: an in-crate test opens a store, acquires a
  connection from its pool and reads `PRAGMA trusted_schema` → `0`. Test-only access to the pool must be
  `#[cfg(test)]` or `pub(crate)`, never public.
- **AC2:** a Fogón state file with a planted trigger is refused and unchanged: open and close a store, add
  `CREATE TRIGGER planted AFTER INSERT ON runtimes BEGIN DELETE FROM projects; END` with a raw connection and close
  it; `SqliteStateStore::open` returns `Unavailable` whose message contains `did not create`; the file is unchanged.
- **AC3:** the same as AC2 with a planted view (`CREATE VIEW planted AS SELECT 1`).
- **AC4 (D1):** the same as AC2 with a trigger whose **name starts with `sqlite_`**, planted with
  `PRAGMA writable_schema = ON` and an `INSERT INTO sqlite_schema (type, name, tbl_name, rootpage, sql) VALUES
  ('trigger', 'sqlite_planted', 'runtimes', 0, 'CREATE TRIGGER sqlite_planted AFTER INSERT ON runtimes BEGIN DELETE
  FROM projects; END')`. Before calling `open`, the test proves the trigger is live: a fresh raw connection inserts a
  project and a runtime and sees the project deleted (then the test restores a copy of the file taken before that
  check, or plants on a second identical file). Then `open` → `Unavailable` with `did not create`, file unchanged.
  A second case plants the same row with `type = 'TRIGGER'` (upper case) and a non-`sqlite_` name.
- **AC5 (D1, unit):** the pure classifier, with no file, returns:
  - Tampered for a Fogón row set plus any one of: `('trigger', 'x', …)`, `('TRIGGER', 'x', …)`, `('View', 'x', …)`,
    `('trigger', 'sqlite_x', …)`, `('view', 'SQLITE_x', …)`, `('weird', 'x', …)`, `('table', 'x',
    'CREATE VIRTUAL TABLE x USING fts5(a)')`, `('table', 'sqlite_x', 'create virtual table …')`,
    `('table', 'x', NULL)`;
  - Foreign for the same extra rows without `schema_migrations`;
  - Empty for no rows and for only internal rows (`('table', 'sqlite_sequence', 'CREATE TABLE sqlite_sequence(name,seq)')`,
    `('index', 'sqlite_autoindex_runtimes_1', NULL)`);
  - Fogón for exactly migration 1's rows with names in another letter case (`RUNTIMES`, `Schema_Migrations`);
  - Foreign for Fogón's rows plus an unknown plain table or index.

S2:

- **AC6:** another application's database is refused and unchanged. Each case creates the file with a raw connection
  in the default rollback journal mode, inserts one row where it has a table, closes it, then asserts
  `SqliteStateStore::open` returns `Unavailable` containing `not a Fogón state database`, the file is unchanged, and a
  raw connection sees no Fogón table (`runtimes`) in it:
  - (a) `CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)`;
  - (b) only `CREATE VIEW v AS SELECT 1` (no tables);
  - (c) **Rails-style (N1):** `CREATE TABLE schema_migrations (version TEXT PRIMARY KEY)` with a row, plus
    `CREATE TABLE ar_internal_metadata (key TEXT PRIMARY KEY, value TEXT)` and `CREATE TABLE users (id INTEGER
    PRIMARY KEY)`;
  - (d) only `CREATE TABLE schema_migrations (version TEXT PRIMARY KEY)` (no other table): refused at step 3e;
  - (e) `schema_migrations (version INTEGER, name TEXT, applied_at INTEGER)` with **no rows** plus `CREATE TABLE
    users (id INTEGER PRIMARY KEY)`: refused at step 3f (today it would get migration 1 applied in full).
- **AC7:** an empty SQLite database is migrated as today: (a) the 0-byte file `prepare_file` creates and (b) a valid
  SQLite file with no objects (created by a raw connection that sets `PRAGMA user_version = 1` and closes). In both,
  `open` succeeds and the store accepts an `insert_runtime`.
- **AC8:** a newer Fogón file is still `NewerSchema` and unchanged when it also has a table this build does not know:
  FOGO-19 AC4's setup (row version 9) plus `CREATE TABLE future_things (id TEXT)` → `NewerSchema { found: 9,
  supported: 1 }`, file unchanged.

S3:

- **AC9:** metacharacter round trip through the port. For each value of the set `'`, `"`, `;`, `--`, `%`, `_` and a
  combined one `x' OR '1'='1"; DROP TABLE runtimes; -- %_`:
  - a scope built from it (e.g. `scope-<value>`), and the same value inside a `remote_id` of a runtime, an agent
    and a project, and inside a project's `home_repo`, are stored with `insert_*` and read back with the by-name
    getter and the list method **exactly equal** (`==` on the returned state values);
  - `record_sync_run` / `sync_runs` round-trips the scope and a change whose `remote_id` holds the value.
- **AC10a:** no match across scopes. With rows stored in scopes `a%` and `a_`, reads in scopes `ab` and `a` return
  nothing, and reads in `a%` return only `a%`'s rows (a `LIKE` or string-concatenated query would leak). Likewise
  scope `x' OR '1'='1` sees no rows of scope `y`.
- **AC10b:** after AC9–AC10a every table still exists (the `DROP TABLE` payload did nothing): a further
  `insert_runtime` succeeds.

Unchanged behavior:

- **AC11:** existing tests stay green without edits to their assertions: new file created and migrated (FOGO-19
  AC1–AC3, including reopening an existing Fogón file in WAL mode, which exercises the read-only inspection),
  newer schema refused (AC4), mismatch (AC5, including `open_with` with extra test migrations, whose table names are
  known names), failing migration rolled back (AC6), non-SQLite file refused (AC7) and every store contract test.
- **AC12:** `make check` green: rustfmt, clippy `-D warnings`, nextest, doctests, coverage ≥ 80% of lines,
  cargo-deny, cargo-machete, typos, architecture, docs. No change to `Cargo.toml` dependency sections, `Cargo.lock`
  package set, `deny.toml`, `[workspace.lints]`, and no `#[allow(...)]` added.

## Data model

No migration, no new table, no column change. `schema_migrations` and migration 1 are untouched (a released migration
is never edited). The inspection reads `sqlite_schema` (SQLite's catalog; `sqlite_master` is the same table), declared
as a static `Iden` enum in `schema.rs` next to the others if `sea-query` needs it.

## Error cases

| Case | Result |
| --- | --- |
| Path is a directory, parent cannot be created, file cannot be created | `Unavailable` (unchanged) |
| File is not SQLite | `Unavailable` (unchanged) |
| File with a hot `-journal` | `Unavailable` from the read-only inspection, file unchanged |
| SQLite file of another application, with or without its own `schema_migrations` | `Unavailable` "not a Fogón state database", file unchanged |
| File with a trigger, view, virtual table or unknown object type, any name | `Unavailable` "did not create" (Foreign wording if it has no `schema_migrations`), file unchanged |
| Fogón file written by a newer Fogón | `NewerSchema` (unchanged), file unchanged |
| Applied migrations differ from this build | `SchemaMismatch` (unchanged) |
| Locked longer than the busy timeout during inspection | `Unavailable` (same as connecting today) |

## Security notes (for the CISO)

- **Inputs:** the state path (caller flag or `FOGON_STATE_PATH`, user-controlled, never from `factory.yaml` or a
  repository) and the contents of that file (untrusted: may be planted, crafted byte by byte including
  `sqlite_schema` rows, or belong to another application). Values written through the port (`scope`, names,
  `remote_id`, `home_repo`) come from `factory.yaml` and the orchestrator.
- **Trust boundary:** the SQLite file. After this issue Fogón writes only to files that are empty or hold exactly
  Fogón's plain tables and indexes (allow list by type and by name, fail closed), and every connection runs with
  `trusted_schema` off. The inspection is read-only, not immutable, and sets no writing pragma. Extension loading stays
  not compiled in (FOGO-19).
- **Residual:** an attacker with write access to the user's state file can still edit Fogón's rows or reshape Fogón's
  own tables (reads map bad values to `Corrupt`); the inspection–migration race needs the same access.
- **Secrets:** none.
- **Error text:** only the quoted path and fixed phrases; never names, types or SQL read from the file.

## How it will be tested

- **Unit / in-crate** (`crates/fogon-sqlite/src/*_tests.rs`): AC1 (pragma on the pool's connections), AC5 (pure
  classifier), and the known-name derivation from the `Migration` list (every table and index of migration 1 is in
  it).
- **Contract / integration** (`crates/fogon-sqlite/tests/store.rs`, public API only, real temporary files): AC2–AC4,
  AC6–AC10b. AC8 may live next to FOGO-19's AC4 test in `migrations_tests.rs`.
- **E2E:** none; no binary uses the store yet. `sync`'s issue covers the CLI path.
- **CI:** `make check` (AC12).
