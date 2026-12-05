# FOGO-21: Harden the SQLite state (CISO findings S1–S3 of FOGO-19)

Status: ready for design review. No new ADR: the change uses only the accepted stack and the libraries of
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
  application's database adds Fogón's tables to it.
- **S3:** SQL injection safety (threat T1) is verified only by reading the code; no test would fail if a refactor
  started building SQL from strings.

## Scope

All changes are inside `crates/fogon-sqlite` (source and tests). `fogon-core` does not change.

- S1: `trusted_schema = OFF` on every connection, **and** refuse a Fogón state file that contains a trigger or a view
  (see "Why S1 needs more than the pragma").
- S2: classify the file before writing anything; refuse a file that is not a Fogón state database.
- S3: a contract test with SQL metacharacters through the port.

## Non-goals

- S4 (deferred write transactions under contention between the CLI and `fogond`): revisit when `fogond` writes.
- S5 (scanners in the CISO runtime): process, not code.
- New dependencies, new `StateError` variants, changes to the port, to `deny.toml` or to any quality gate.
- Detecting a foreign file that *does* have a `schema_migrations` table (another tool using the same table name):
  the existing migration check already fails it with `SchemaMismatch` unless its rows match Fogón's exactly.
- Repairing, cleaning or backing up a refused file. Fogón refuses and leaves it alone.

## Why S1 needs more than the pragma

`PRAGMA trusted_schema = OFF` only stops triggers, views, `CHECK` constraints, defaults and indexes from calling SQL
functions and virtual tables that are not marked innocuous. **A trigger made of plain SQL statements still fires**
(for example `AFTER INSERT ON runtimes BEGIN DELETE FROM agents; END`). So the pragma alone does not meet the goal
of the issue ("a planted database file cannot run SQL through triggers or views on Fogón's writes").

Fogón's schema has no triggers and no views (migration 1 creates only tables and indexes). So the adapter also
refuses a Fogón state file that has any trigger or view. This is the simplest control that meets the goal: one
read of `sqlite_schema` that the S2 check already needs. Trade-off: a future migration that adds a trigger or a
view must also add it to an explicit allow list in the adapter (by name), and its test must cover that.

## Behavior

### Opening sequence of `SqliteStateStore::open` / `open_with`

1. `prepare_file(path)` as today (directory `0700`, file `0600`, created only when missing).
2. **Inspect** the file with a short-lived connection that cannot change it:
   - Same file, `create_if_missing(false)`, `busy_timeout` as today, `trusted_schema = OFF`, **no `journal_mode`
     pragma** (switching to WAL rewrites the database header, which would modify a foreign file) and no other
     pragma that writes. `read_only(true)` is preferred if it works for files already in WAL mode; either way the
     main file must not change (AC4).
   - One `SELECT type, name FROM sqlite_schema` built with `sea-query` (static identifiers, no SQL string literal in
     non-test code, as AC16 of FOGO-19 requires). Rows whose name starts with `sqlite_` are SQLite's own and are
     ignored.
   - The connection is closed before step 3.
3. Classify, first match wins:

   | Contents of `sqlite_schema` (ignoring `sqlite_*`) | Class | Result |
   | --- | --- | --- |
   | Nothing (new 0-byte file, or an empty SQLite database) | Empty | continue: open the pool and migrate, as today |
   | A table named `schema_migrations`, and no trigger or view | Fogón | continue: open the pool and migrate, as today |
   | A table named `schema_migrations`, and a trigger or a view | Tampered | `Unavailable`, nothing written |
   | Anything else (tables, indexes, views or triggers, no `schema_migrations` table) | Foreign | `Unavailable`, nothing written |

4. Open the pool with today's options plus `.pragma("trusted_schema", "OFF")` (so every connection the pool ever
   opens has it), then run `migrate` as today: `NewerSchema` and `SchemaMismatch` behave exactly as before.

A file that is not SQLite at all still fails in step 2 or 4 with `Unavailable`, as FOGO-19 AC7 requires.

### Error messages

Both refusals use the existing `StateError::Unavailable(String)`, so the display is `state database unavailable: …`.
The text starts with the quoted path (as `unavailable()` does today, through `quote`) and then:

- Foreign: `not a Fogón state database (it has tables but no schema_migrations); check --state or FOGON_STATE_PATH`
- Tampered: `the Fogón state database has a trigger or view Fogón did not create; refusing to use it`

They never list the foreign file's table, trigger or view names (they are untrusted text; threat T8). Exact wording
may be adjusted by the Developer, but each message must contain the phrases asserted in AC4 and AC2.

### Race note

Between inspection (step 2) and migration (step 4) another process could change the file. That needs local write
access to the user's own file and is accepted (same trust model as FOGO-19 T6). No locking is added for it.

## Acceptance criteria

Every test uses its own `tempfile::tempdir()` database. "Through the port" means `SqliteStateStore::open` plus the
`StateStore` methods; in-crate tests (`src/*_tests.rs`) are allowed only where the port cannot observe the property
(AC1).

S1:

- **AC1:** every connection of the store's pool has `trusted_schema` off: an in-crate test opens a store, acquires a
  connection from its pool and reads `PRAGMA trusted_schema` → `0`. Test-only access to the pool must be
  `#[cfg(test)]` or `pub(crate)`, never public.
- **AC2:** a Fogón state file with a planted trigger is refused and left unchanged: open and close a store (normal
  file), then with a raw connection add `CREATE TRIGGER planted AFTER INSERT ON runtimes BEGIN DELETE FROM
  projects; END` and close it; read the file bytes; `SqliteStateStore::open` returns `Unavailable` whose message
  contains `trigger or view`; the file bytes are identical afterwards.
- **AC3:** the same as AC2 with a planted view (`CREATE VIEW planted AS SELECT 1`) instead of a trigger.

S2:

- **AC4:** another application's database is refused and left byte-for-byte unchanged: create a SQLite file with a
  raw connection in the default rollback journal mode (`CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)`,
  one row), close it, read its bytes; `SqliteStateStore::open` returns `Unavailable` whose message contains
  `not a Fogón state database`; afterwards the bytes are identical, and a raw connection shows no
  `schema_migrations` table and no Fogón table.
- **AC5:** a file whose only objects are views, triggers or indexes but no `schema_migrations` table is Foreign too:
  covered by one case of AC4's test with only `CREATE VIEW v AS SELECT 1`.
- **AC6:** an empty SQLite database (a valid file with no objects, e.g. created with `PRAGMA user_version = 0` and
  `VACUUM`, or simply the 0-byte file `prepare_file` creates) is migrated as today: `open` succeeds and the store
  accepts an `insert_runtime`.

S3:

- **AC7:** metacharacter round trip through the port. For each value of the set
  `'`, `"`, `;`, `--`, `%`, `_` and a combined one `x' OR '1'='1"; DROP TABLE runtimes; -- %_`:
  - a scope built from it (e.g. `scope-<value>`), and the same value inside a `remote_id` of a runtime, an agent
    and a project, and inside a project's `home_repo`, are stored with `insert_*` and read back with the by-name
    getter and the list method **exactly equal** (`==` on the returned state values);
  - `record_sync_run` / `sync_runs` round-trips the scope and a change whose `remote_id` holds the value.
- **AC8:** no match across scopes. With rows stored in scope `a%` and `a_`, reads in scope `ab` and `a`
  return nothing, and reads in `a%` return only `a%`'s rows (a `LIKE` or string-concatenated query would leak).
  Likewise scope `x' OR '1'='1` sees no rows of scope `y`.
- **AC9:** after AC7–AC8 every table still exists (the `DROP TABLE` payload did nothing): a further
  `insert_runtime` succeeds.

Unchanged behavior (existing tests must stay green without edits to their assertions):

- **AC10:** new file created and migrated (FOGO-19 AC1–AC3), newer schema refused (AC4), mismatch (AC5), failing
  migration rolled back (AC6), non-SQLite file refused (AC7) and every store contract test.
- **AC11:** `make check` green: rustfmt, clippy `-D warnings`, nextest, doctests, coverage ≥ 80% of lines,
  cargo-deny, cargo-machete, typos, architecture, docs. No change to `Cargo.toml` dependency sections, `Cargo.lock`
  package set, `deny.toml`, `[workspace.lints]` or any `#[allow(...)]` added.

## Data model

No migration, no new table, no column change. `schema_migrations` and migration 1 are untouched (a released migration
is never edited). The inspection reads `sqlite_schema` (SQLite's catalog; `sqlite_master` is the same table). If
`sea-query` needs it, the catalog columns are declared as a static `Iden` enum in `schema.rs`, next to the others.

## Error cases

| Case | Result |
| --- | --- |
| Path is a directory, parent cannot be created, file cannot be created | `Unavailable` (unchanged) |
| File is not SQLite | `Unavailable` (unchanged) |
| SQLite file of another application | `Unavailable` "not a Fogón state database", file unchanged |
| Fogón file with a trigger or view | `Unavailable` "trigger or view", file unchanged |
| Fogón file written by a newer Fogón | `NewerSchema` (unchanged) |
| Applied migrations differ from this build | `SchemaMismatch` (unchanged) |
| Locked longer than the busy timeout during inspection | `Unavailable` (same as connecting today) |

## Security notes (for the CISO)

- **Inputs:** the state path (caller flag or `FOGON_STATE_PATH`, user-controlled, never from `factory.yaml` or a
  repository) and the contents of that file (untrusted: may be planted or belong to another application). Values
  written through the port (`scope`, names, `remote_id`, `home_repo`) come from `factory.yaml` and the orchestrator.
- **Trust boundary:** the SQLite file. After this issue Fogón writes only to files that are empty or look like a
  Fogón state database without triggers or views, and every connection runs with `trusted_schema` off. Extension
  loading stays not compiled in (FOGO-19).
- **Residual:** an attacker with write access to the user's state file can still edit Fogón's rows (they are the
  user's own data; integrity checks on read already map bad values to `Corrupt`). The inspection–migration race
  needs the same access.
- **Secrets:** none.
- **Error text:** only the quoted path and fixed phrases; never names read from the file.

## How it will be tested

- **Unit / in-crate** (`crates/fogon-sqlite/src/*_tests.rs`): AC1 (pragma on the pool's connections). The
  classification may be a pure function over the `(type, name)` rows of `sqlite_schema`, unit-tested for each class
  of the table above.
- **Contract / integration** (`crates/fogon-sqlite/tests/store.rs`, public API only, real temporary files): AC2–AC9.
  Raw `sqlx` connections in tests are fine for planting objects and checking the file afterwards.
- **E2E:** none; no binary uses the store yet. `sync`'s issue will cover the CLI path.
- **CI:** `make check` (AC11).
