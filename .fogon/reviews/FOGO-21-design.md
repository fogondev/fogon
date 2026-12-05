# FOGO-21 design review (CISO): harden the SQLite state (S1–S3 of FOGO-19)

## Round 2 (spec at `f6432fb`): approved

**Verdict: approved.** No blocking findings. The first round is kept below for the record.

| Round-1 finding | Resolution in the revised spec | Status |
| --- | --- | --- |
| D1 (blocking) | Allow list by type: only `type` exactly `table`/`index` counts as plain, and a `table` row also needs `sql` starting with `CREATE TABLE` (no virtual tables, no `NULL` sql). Any other row fails closed whatever its name. The `sqlite_` exemption applies only to plain rows and ignores case. AC4 plants a live `sqlite_planted` trigger through `writable_schema` and an upper-case `TRIGGER` row. AC5 unit-tests the classifier. | Closed |
| N1 | The Fogón class is strict: every non-internal object must have a known name, derived from the `Migration` list. `schema_migrations` is read only after the type check, and an unreadable table means Foreign. AC6c–e cover Rails-style files and an empty foreign `schema_migrations`. | Closed |
| N2 | The inspection must never use `immutable(true)`; the spec gives the reason. | Closed |
| N3 | `read_only(true)` is required. If it fails on a WAL Fogón file, the Developer stops and asks. | Closed |
| N4 | The Developer must confirm the `sqlx` 0.9.1 defaults in the PR; AC6's byte-equality checks back this up. | Closed (verify at security_review) |

Checked and accepted:

- **Order 3d before 3e.** A planted `schema_migrations` is read only when it is a plain table, so the read cannot go through a view or trigger.
- **Index rows.** Index rows are not checked for `sql`. That is safe: when SQLite loads an existing file it requires each row's `type` to match its `sql` statement, so an `index` row cannot hold a trigger, and a mismatch already fails the open as a corrupt schema. Expression indexes, `CHECK` constraints and defaults cannot write, and with `trusted_schema` off they cannot call unsafe functions.
- **The two calls the Architect left open.** A newer Fogón file that adds a trigger is reported as Tampered, and a foreign file with `schema_migrations(version, name)` and a high version is reported as `NewerSchema`. In both cases nothing is written, so the only problem is the wording of the error. Accepted.
- **Plain tables named `sqlite_*`.** A crafted file may contain them; they are exempted as internal but carry no code. Accepted.

Non-blocking notes for the implementation, to be checked at `security_review`:

- **R1.** Decoding `sqlite_schema` must fail closed. If `type`, `name` or `sql` does not decode as text (for example a planted BLOB `sql`), the result is `Unavailable` or Foreign. It must never panic or count as plain. The error must not echo the value.
- **R2.** The AC4 test that plants through `writable_schema` must first prove the trigger is live, as the spec requires. Otherwise a test that silently plants nothing would pass.
- **R3.** The known-name derivation needs its own unit test: every table and index of migration 1 must be in the set, as the spec's "How it will be tested" says.

---

## Round 1 (spec at `edfa568`): rejected

Gate: `design_review`. Spec: `.fogon/specs/FOGO-21.md` at `edfa568` on `fogon/FOGO-21`. Source findings:
`.fogon/reviews/FOGO-19-security.md` (S1–S3). Code read: `crates/fogon-sqlite/src/{store,migrations,db}.rs`.

**Verdict: rejected.** One blocking finding (D1): the new trigger/view check, as specified, can be bypassed by the very
planted file it is meant to stop. The fix is a short change to the classification rule. Everything else in the spec is
sound; the Architect was right that the pragma alone does not meet S1, and right to inspect before WAL.

## Threat model

| Asset / input | Trust | Notes |
| --- | --- | --- |
| State path (`--state`, `FOGON_STATE_PATH`) | user | never from `factory.yaml` or a repo (unchanged) |
| Contents of the file at that path | **untrusted** | may be planted, crafted by hand (including `sqlite_schema` rows written with `writable_schema`), or belong to another app |
| Values written through the port | semi-trusted | from `factory.yaml` / orchestrator; S3 tests cover metacharacters |
| Other applications' databases | asset | must never be modified by a misdirected path (S2) |
| Error messages | output | must not echo names read from the file (T8) |

| # | Threat | Spec control | Assessment |
| --- | --- | --- | --- |
| T1 | SQL injection through port values | AC7–AC9 metacharacter + `LIKE` wildcard + payload tests | OK, covers S3 fully (adds sync runs and `LIKE` leaks; good) |
| T3a | Planted trigger runs SQL on Fogón writes | refuse a Fogón file with a trigger/view (AC2, AC3) | **Bypassable as written (D1)** |
| T3b | Planted view/trigger/default calls unsafe functions | `trusted_schema = OFF` on every pool connection (AC1) and on the inspection connection | OK |
| T5 | Misdirected path to another app's DB | inspect with a non-writing connection before WAL; refuse "Foreign" (AC4–AC5) | OK for files without `schema_migrations`; gap for files that have one (N1) |
| T5b | Inspection itself modifies the file | no `journal_mode`, `read_only` preferred, byte-equality assertions | OK; see N2, N3 |
| T8 | Error text leaks file content | fixed phrases + quoted path only | OK |
| — | Inspect/migrate race | accepted (needs write access to the user's own file) | Accepted, same trust model as FOGO-19 T6 |
| — | New dependencies / gate changes | none (AC11) | OK |

## Findings

### D1 (blocking): the trigger/view check trusts the `sqlite_` name prefix and (implicitly) the `type` spelling

- **Where:** spec, "Opening sequence", step 2 ("Rows whose name starts with `sqlite_` are SQLite's own and are
  ignored") and the classification table in step 3.
- **Issue:** the attacker this check exists for controls the file's bytes, not SQL. A crafted file can carry a
  `sqlite_schema` row (written with `PRAGMA writable_schema = ON` or by editing the page) for a trigger named
  `sqlite_planted`. `CREATE TRIGGER sqlite_x` is rejected only for statements a user types; when SQLite loads the
  schema of an existing file, `sqlite3CheckObjectName` only checks that the row's `type`/`name`/`tbl_name` agree with
  its `sql`, and that comparison is case-insensitive. So:
  1. a trigger named `sqlite_…` is skipped by the spec's filter, the file is classified "Fogón", and the trigger
     fires on Fogón's next `INSERT` (for example `DELETE FROM projects`), which is exactly the S1 goal failing;
  2. a row with `type = 'TRIGGER'` (upper case) also loads, and an implementation that compares `type = 'trigger'`
     case-sensitively would miss it.
  SQLite's own internal objects are only tables and indexes (`sqlite_sequence`, `sqlite_stat1..4`,
  `sqlite_autoindex_*`); SQLite never creates a trigger or a view.
- **Fix expected (spec text + tests):**
  - Classify by an **allow list of types**: a row counts as harmless only if `type` is exactly `table` or `index`
    (byte-for-byte, lower case). Any other value, whatever its case or name (`trigger`, `view`, `TRIGGER`, anything
    unknown), makes a file with `schema_migrations` **Tampered** and a file without it **Foreign**. Fail closed.
  - The `sqlite_` exemption applies **only to `table`/`index` rows**, and compares the prefix case-insensitively.
  - Match `schema_migrations` case-insensitively too (SQLite identifiers are case-insensitive), or state why exact
    match is enough.
  - Add tests: AC2 variant with a trigger named `sqlite_planted` planted through `writable_schema` (the test may use
    raw SQL), and a unit test of the pure classifier with `TRIGGER`/`View`/unknown type values and `sqlite_`-named
    triggers and views.

### N1 (non-blocking, recommended in this issue): a foreign file that has its own `schema_migrations` is still written

- **Where:** spec, "Non-goals" (fourth bullet) and the "Fogón" row of step 3.
- **Issue:** the spec says such a file "fails with `SchemaMismatch` unless its rows match Fogón's exactly". With
  today's code that is not true before writing: the pool switches the file to WAL (header rewrite) and `migrate` runs
  `CREATE UNIQUE INDEX IF NOT EXISTS idx_schema_migrations_version` on the foreign table before it reads any row. Then
  a Rails-style table (`version` only, no `name`) fails with `Unavailable`, after the writes; a foreign table with
  `version`/`name` columns and no rows gets migration 1 applied in full. Rails development databases
  (`db/development.sqlite3`, which has `schema_migrations`) are common on the target users' machines, so this is the
  most likely real misdirection.
- **Fix suggested:** make the "Fogón" class strict: every `table`/`index` row not exempted as `sqlite_*` must be a name
  that this build's migrations create (`schema_migrations`, its index, and the table and index names of every known
  migration, derived from the `Migration` list so no hand-kept list drifts). Anything else is Foreign (no
  `schema_migrations` in Fogón's set) or Tampered. This also removes the "future trigger needs an allow list" trade-off
  for tables. At minimum, correct the non-goal's wording so it does not claim "nothing written".

### N2 (non-blocking): do not use `immutable=1` for the inspection connection

- A Fogón file in WAL mode can hold its newest schema (including a planted trigger) in the `-wal` file. `immutable`
  ignores the WAL, so the inspection would see an old schema. `read_only(true)` (or a normal connection with no
  writing pragma) is fine. State it in the spec so the Developer does not reach for it to get "unchanged" for free.

### N3 (non-blocking): hot journal of a foreign file

- If a foreign rollback-journal database has a hot `-journal` next to it, a read-write inspection connection rolls it
  back (modifying the file). `read_only(true)` makes SQLite refuse instead (`SQLITE_READONLY_ROLLBACK` → `Unavailable`),
  which is the safer result. This is another reason to prefer `read_only(true)`; no test needed.

### N4 (non-blocking): `sqlx` connect defaults

- Confirm in the implementation that `SqliteConnectOptions::new()` of `sqlx` 0.9 sets no writing pragma by default for
  the inspection connection (it sets `foreign_keys`, which does not write). AC4's byte-equality assertion catches a
  regression; mention the check in the PR.

## Acceptance criteria check

S1: AC1–AC3 present; D1 adds a bypass case. S2: AC4–AC6 present, byte-equality asserted; N1 would add a Rails-style
case. S3: AC7–AC9 complete and stronger than the issue asked. Unchanged behavior: AC10–AC11. No new dependency, no gate
change, no secrets.

## Residual risk after D1 is fixed

Low. An attacker with write access to the user's state file can still edit Fogón's rows (mapped to `Corrupt` on read
when malformed) and race the inspection; both need the user's own file permissions and were accepted in FOGO-19.
