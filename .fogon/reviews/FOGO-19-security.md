# FOGO-19 security review (CISO): PR #6, state store in SQLite

Gate: `security_review`. Pull request: https://github.com/fogondev/fogon/pull/6 (`fogon/FOGO-19` → `develop`),
code at `eaf037b`, head `1d6f917` (DevOps integration report). Threat model: `.fogon/reviews/FOGO-19-design.md`.
Spec: `.fogon/specs/FOGO-19.md`. ADR: `.fogon/adr/0004-sqlite-state-libraries.md` (accepted).

**Verdict: approved.** No blocking findings. No scanner high or critical result. Five non-blocking findings (S1–S5).
Three are design-review items that were not taken up (N2, N3, N4). None of them is exploitable with the current
trust model (the state path never comes from `factory.yaml`).

## Scanners

`semgrep`, `gitleaks` and `trivy` are still not installed in the CISO runtime (command not found; same as FOGO-15
and FOGO-18). I used the PR's `security` workflow, run 47573864956, on the merge commit `68d5e6f` (head `1d6f917`
merged into `develop` `114c76e`). All jobs passed:

| Scanner | Command (from the CI log) | Result |
| --- | --- | --- |
| semgrep | `semgrep scan --config p/default --error --metrics off` | 0 findings (405 rules, 123 files) |
| gitleaks | full history of the merge ref | `no leaks found` (57 commits) |
| trivy 0.70.0 | `trivy fs .` (vuln, secret, misconfig; HIGH, CRITICAL) | `Cargo.lock`: 0 vulnerabilities; clean |

`ci / deny` (cargo-deny: advisories, licenses, bans, sources) also passed, together with `lint`, `test`, `coverage`
and `architecture` (run 47573865006). Note: `p/default` has limited Rust rules, so the manual review below carries
most of the weight.

## Supply chain (AC19)

- `[workspace.dependencies]` adds exactly ADR 0004's four crates with the approved features: `sea-query` 1.0.2
  (`backend-sqlite`, `derive`, no defaults), `sea-query-sqlx` 0.9.1 (`sqlx-sqlite`), `sqlx` 0.9.1 (no defaults;
  `sqlite-bundled`, `runtime-tokio`), `uuid` 1.29.3 (no defaults; `std`, `v7`). They are used only by `fogon-sqlite`.
  `fogon-core` gains no dependency.
- No `sqlite-load-extension`, `macros`, `migrate`, `any`, `json` or TLS feature. `backend-postgres` appears only in
  `[dev-dependencies]` (AC16). `tokio` is a dev-dependency only.
- Bundled SQLite: `libsqlite3-sys` 0.40.0 ships SQLite **3.54.1** (`sqlite3/sqlite3.h`), so it is at least 3.50.2
  (CVE-2025-6965), as the design review asked.
- `deny.toml`: the only change is `{ allow = ["Zlib"], crate = "foldhash" }` plus a comment, from merging
  `fogon/FOGO-20`. It is the exception the human approved, per crate, and the Developer did not edit it. FOGO-20 must
  land before or together with this PR.

## Review against the threat model

| # | Threat / control | Result |
| --- | --- | --- |
| T1 | SQL injection | Every statement is built by `sea-query`, and values are bound through `build_sqlx` (`db.rs` `exec`/`fetch`). `AssertSqlSafe` wraps only builder output: the parameterized queries, and the static schema statements of the migrations, which hold no user values. Non-test code has no SQL string literal, `.custom(...)` or raw expression. Identifiers are static enums. OK |
| T2 | Cross-scope access | Every read, delete and existence check filters by `scope`. Updates first confirm the id in the scope (`name_of`) inside the same transaction, then update by id. Agent→runtime and team→agent references are checked in the scope. Covered by AC8–AC10. OK |
| T3 | Hostile or corrupt file | Rows are parsed into domain types, and a bad value is `Corrupt` (AC13, including sync runs). No panics on read paths: no `unwrap` or `expect` in non-test code, only `unwrap_or` fallbacks. Extension loading is not compiled in. `trusted_schema` is not set (S1). Mostly OK |
| T4 | File permissions | `prepare_file` creates the directory with `DirBuilder` mode `0700` and the file with `create_new` + mode `0600` **before** connecting, so there is no world-readable window (design N1 done). AC1 asserts both modes. OK |
| T5 | Writing into a non-Fogón SQLite database | Not handled: `migrate` creates `schema_migrations` and applies migration 1 in any valid SQLite file (S2). A non-SQLite file is rejected (AC7). |
| T6 | Concurrency | Pool size 1, WAL, 5 s busy timeout, foreign keys on. Write transactions are deferred (`pool.begin()`); uniqueness and foreign keys are enforced by the database, so integrity holds (S4). OK |
| T7 | Partial migration | Each migration runs in one transaction with its `schema_migrations` row; tested by AC6. OK |
| T8 | Error messages | Driver and IO text, paths, ids and names all go through `quote`. `Corrupt` echoes only the offending field value (an enum id, a name or an ID), never a whole row. Nothing is logged. OK |
| T9 | Tests touching real state | Every test uses `tempfile::tempdir()`. `resolve_state_path` is pure, with no environment reads. OK |
| T10 | Secrets | None stored or handled. gitleaks is clean. OK |

**Deviation reviewed:** `schema_migrations` uses primary key `(version, name)` plus a unique index on `version`, not
`version` alone, to avoid an `integer` key aliasing the `rowid` (AC15). It has no security effect: version
uniqueness is still enforced by the database, and the name check of the runner is unchanged. Accepted.

## Findings

### S1 (non-blocking, design N2 not addressed): `trusted_schema` not disabled

- **Where:** `crates/fogon-sqlite/src/store.rs:44-48` (connect options).
- **Issue:** a planted database file can still carry triggers and views that run SQL on Fogón's writes. The risk is
  low, because the file is the user's own and its path is never taken from a repository.
- **Fix suggested:** add `.pragma("trusted_schema", "OFF")` to the connect options in a follow-up.

### S2 (non-blocking, design N3 not addressed): any SQLite file is migrated

- **Where:** `crates/fogon-sqlite/src/migrations.rs` `migrate` (step 1 creates `schema_migrations` unconditionally).
- **Issue:** if `FOGON_STATE_PATH` points at another application's SQLite database by mistake, Fogón adds its eight
  tables to it. The change is additive and never destroys data.
- **Fix suggested:** when `schema_migrations` is absent and other tables exist, return `Unavailable` ("not a Fogón
  state database"). Do this before `sync` wires the path to the CLI.

### S3 (non-blocking, design N4 not addressed): no metacharacter round-trip test

- **Where:** `crates/fogon-sqlite/tests/store.rs`.
- **Issue:** T1 is verified by reading the code, not by a test. A future refactor to string-built SQL would not fail
  any test (AC16's review rule is the only guard).
- **Fix suggested:** one contract test with `'`, `"`, `;`, `--`, `%` and `_` in `scope`, `remote_id` and `home_repo`,
  asserting an exact round trip and no match across scopes.

### S4 (non-blocking, design N5): deferred write transactions, not stated in the PR

- **Where:** `crates/fogon-sqlite/src/store.rs:64-66`.
- **Issue:** under contention between the CLI and `fogond`, a write can fail early with `Unavailable` instead of
  waiting. Integrity is not affected.
- **Fix suggested:** revisit when `fogond` writes to the state.

### S5 (non-blocking, process): scanners still missing in the CISO runtime

- Repeat of FOGO-15 S3 and FOGO-18 S2. The review relies on CI logs. Install `semgrep`, `gitleaks` and `trivy` in the
  CISO runtime.

## Residual risk

Low. The store is local, user-owned and parameterized throughout. The remaining items are hardening against a
misdirected or planted state file, which an attacker cannot do through a repository. Two items carry over to
`sync`'s security review: path-encode `remote_id` in URLs, and apply FOGO-17 N4 to `home_repo` before it reaches
`git`.
