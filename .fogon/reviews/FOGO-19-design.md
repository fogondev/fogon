# FOGO-19 design review (CISO): state in SQLite with migrations

Gate: `design_review`. Reviewed: `.fogon/specs/FOGO-19.md` and `.fogon/adr/0004-sqlite-state-libraries.md`
(accepted by the human, option A) on branch `fogon/FOGO-19` at `f1bc90f`; `docs/DESIGN.md` ("factory.yaml, estado y
persistencia", D8, D28); `.fogon/reviews/FOGO-17-design.md` (N4). Contract: none (`.fogon/contracts/multica.yaml`
unchanged; the interface is the `StateStore` port).

**Verdict: approved.** No blocking findings. Five non-blocking findings (N1–N5) for the Developer and for the
security review of the pull request.

## Threat model

### Assets

| Asset | Sensitivity |
| --- | --- |
| `state.db`: names, orchestrator IDs, `home_repo` URLs, sync history | Low–medium: personal, not secret. Integrity matters more: `sync` will create/delete orchestrator objects from it. |
| Other files the user can write (through a misdirected state path) | Medium: integrity of unrelated data. |
| The process (memory safety of the bundled SQLite C code) | High, but only reachable through a hostile database file. |

No secrets are stored (spec "Security"): the token and the environment never reach the store. Checked against the
data model: no column holds a credential.

### Inputs and trust boundaries

1. **State path**: caller argument, `FOGON_STATE_PATH`, or `~/.fogon/state.db`. Never from `factory.yaml`, so a cloned
   repository cannot redirect it (the FOGO-17 F1 class of attack does not apply). Whoever sets the environment
   already controls the process.
2. **Values through the port**: `Name` (validated), `StateScope` and `RemoteId` (validated: length, no control
   characters), `home_repo` (free `String`), enums. They come from `factory.yaml` and the orchestrator's responses.
3. **The database file content**: read back on every query. User-owned, `0600` in a `0700` directory when Fogón
   creates it; trusted for confidentiality, treated as untrusted for parsing (rows validated into domain types,
   `Corrupt` instead of panic).
4. **Supply chain**: ~55 new lock entries, SQLite compiled from bundled C sources, one `Zlib` exception (`foldhash`).

### Abuse cases

| # | Threat | Handled by | Status |
| --- | --- | --- | --- |
| T1 | SQL injection through names, scope, `remote_id`, `home_repo` | Every value bound by `sea-query`/`sea-query-sqlx`; no SQL strings in non-test code (AC16 review rule); identifiers are static | Covered (see N4 for a test) |
| T2 | Rows of another factory/workspace read or overwritten (cross-scope confusion making `sync` act on the wrong objects) | `StateScope` on every top-level table, unique per scope, cross-table checks in the same transaction, AC8–AC10 | Covered |
| T3 | Hostile or corrupt database file → panic, wrong data accepted | Read-back validation, `Corrupt` (AC13), `NewerSchema`/`SchemaMismatch` checks (AC4/AC5), extension loading not compiled in | Covered (see N2) |
| T4 | State file readable by other local users | Directory `0700`, file `0600` on create (AC1) | Covered (see N1 for how) |
| T5 | State path points at another SQLite database (user mistake or a wrong `FOGON_STATE_PATH`): Fogón adds its tables to it | Not addressed: step 1 of the runner creates `schema_migrations` in any valid SQLite file | N3 |
| T6 | Concurrent writers (CLI + `fogond`) corrupt state or break invariants | WAL, busy timeout, pool size 1, DB-enforced uniqueness and foreign keys | Covered (see N5) |
| T7 | Partial migration leaves an inconsistent schema | One transaction per migration with its `schema_migrations` row (AC6) | Covered |
| T8 | Driver error text leaks row contents or injects terminal escapes | Driver text only through the `shared` quoting helper (one line, escaped, truncated) | Covered |
| T9 | Tests touch the real `~/.fogon/state.db` | Pure `resolve_state_path`, temp file per test (AC14, AC17) | Covered |
| T10 | `home_repo` later passed to `git`, `remote_id` later placed in URLs | Deferred to `sync`'s spec explicitly (FOGO-17 N4; path-encode `remote_id`) | Covered by deferral, to be checked at that gate |
| T11 | Vulnerable or unlicensed dependency, vulnerable bundled SQLite | ADR 0004 exact tree and features, cargo-deny, single human-approved `foldhash` exception (FOGO-20), Dependabot | Covered (see N2 for the SQLite version) |
| T12 | Enumeration, rate abuse, authorization, logging | N/A: local library, no server, no auth surface, nothing logged | N/A |

## Findings

### N1 (non-blocking): create the file `0600` atomically, not by `chmod` after SQLite creates it

- **Where:** spec, "Connection and single writer" (file created with mode `0600`); AC1.
- **Issue:** if the file is created by the driver (`create_if_missing`), SQLite creates it with `0644 & ~umask` and
  a later `chmod` leaves a window where it is world-readable. AC1 only checks the final mode, so it would not catch
  this.
- **Fix expected:** create the directory with `DirBuilder` mode `0700` and the file with
  `OpenOptions::new().create_new(true).mode(0o600)` (ignore `AlreadyExists`) **before** connecting, then connect
  without relying on the driver to create it. SQLite gives the `-wal`/`-shm` files the same mode as the database
  file, so they are covered too. Checked in the security review.

### N2 (non-blocking): harden the connection against a hostile database file, and correct the claim

- **Where:** spec, "Security" ("A database file planted by someone else can at most make reads fail; it cannot
  execute code") and the connect options.
- **Issue:** without extensions, a planted file cannot load native code, but it can contain triggers and views that
  run SQL on Fogón's writes (for example, a trigger on `runtimes` that rewrites other rows), and crafted database
  files have historically been a memory-safety attack surface of SQLite itself. The real risk is low because the
  file is user-owned and its path is not attacker-controlled, but the sentence overstates the guarantee.
- **Fix expected:** in the SQLite connect options (not a migration), set `trusted_schema = OFF` (and enable defensive
  mode if the driver exposes it). In the PR description, record the bundled SQLite version of `libsqlite3-sys`;
  it should be at least 3.50.2 (fix for CVE-2025-6965). Reword the claim to "cannot load code; the file is trusted
  to be the user's own".

### N3 (non-blocking): do not migrate a SQLite database that is not Fogón's

- **Where:** spec, "Migrations", step 1 ("Create `schema_migrations` if missing"); AC7.
- **Issue:** a valid SQLite file that belongs to another application (a wrong `FOGON_STATE_PATH`, a path typo) gets
  `schema_migrations` and the seven state tables added to it. The change is additive, but it silently writes into
  someone else's data, and AC7 only protects files that are not SQLite at all.
- **Fix expected:** if `schema_migrations` is absent and the database already has any table, fail with
  `Unavailable` ("not a Fogón state database") and write nothing. Add that case to AC7.

### N4 (non-blocking): an explicit test for bound parameters

- **Where:** "How it is tested"; T1 relies on review only.
- **Fix expected:** one contract test that stores and reads back values containing SQL metacharacters
  (`'`, `"`, `;`, `--`, `%`, `_`) in `scope`, `remote_id` and `home_repo`, and checks that the values round-trip
  exactly and that a `LIKE`-style wildcard in a scope does not match other scopes.

### N5 (non-blocking): write transactions and cross-process races

- **Where:** "Connection and single writer"; port rules that check references then write.
- **Issue:** a deferred transaction that reads, then writes, can fail with `SQLITE_BUSY` without waiting for the
  busy timeout when another process committed in between. Integrity holds (foreign keys and unique indexes are
  enforced by the database), so the only effect is an `Unavailable` that the user sees under contention.
- **Fix expected:** start write transactions as immediate if `sqlx` offers it without a SQL string literal;
  otherwise keep the current design and say in the PR that the reference checks stay correct because the database
  enforces the foreign keys and uniqueness. Not a gate for this issue.

## Notes for the security review of the pull request

- Production dependencies and features exactly as in ADR 0004 (`cargo tree -e features`); no `sqlite-load-extension`,
  `macros`, `migrate`, `any`, `json`, TLS; `backend-postgres` only in `[dev-dependencies]`.
- `deny.toml` changed only by FOGO-20 (`foldhash` exception), not by the Developer's PR.
- No SQL string literals, `.custom(...)` or raw expressions in non-test code of `fogon-sqlite`.
- `Corrupt`/`Unavailable` messages go through the quoting helper; no row contents beyond IDs and names.
- N1–N5 above, if addressed.
