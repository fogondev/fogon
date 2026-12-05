# FOGO-21 security review (CISO): PR #7, harden the SQLite state

Gate: `security_review`. Pull request: https://github.com/fogondev/fogon/pull/7 (`fogon/FOGO-21` → `develop`). The code
is at `4c75b08`; the head is `f0072d0`, which is the DevOps integration report. The threat model and the approved spec
are in `.fogon/reviews/FOGO-21-design.md` (round 2) and `.fogon/specs/FOGO-21.md` (`f6432fb`).

**Verdict: approved.** There are no blocking findings and no scanner high or critical result. There are two
non-blocking findings (S1 and S2 below).

## Scanners

`semgrep`, `gitleaks` and `trivy` are still not installed in the CISO runtime (`command not found`, the same as in
FOGO-19 S5). I used the PR's `security` workflow instead: run 47579046259, `pull_request` event, head `f0072d0`, which
GitHub merged into `develop` `968c320` as `a9001d9`.

| Scanner | Command (from the CI log) | Result |
| --- | --- | --- |
| semgrep | `semgrep scan --config p/default` | 0 findings, 0 blocking (405 rules, 130 files) |
| gitleaks v8.30.1 | `gitleaks git /repo --redact --verbose --exit-code 1` (full history) | `no leaks found` (66 commits) |
| trivy | `trivy fs .`, severity HIGH and CRITICAL | `Cargo.lock`: 0 vulnerabilities |

Run 47579046289 passed `deny`, `lint`, `test`, `coverage` and `architecture`.

**Supply chain.** The diff touches only `crates/fogon-sqlite/src/**` and `crates/fogon-sqlite/tests/**`. It does not
change `Cargo.toml`, `Cargo.lock`, `deny.toml`, `[workspace.lints]`, or any `#[allow]` attribute (AC12).

## Review against the threat model

| # | Threat / control | Where | Result |
| --- | --- | --- | --- |
| T3b | `trusted_schema` off on every connection | `store.rs` pool options `.pragma("trusted_schema", "OFF")`; inspection connection too. sqlx applies pragmas on each new connection. AC1 reads it from a pooled connection. | OK |
| T3a / D1 | Allow list by type, fail closed, names not trusted | `inspect.rs` `is_plain`: only an exact `index`, or an exact `table` whose `sql` starts with `CREATE TABLE`. `is_internal` exempts only rows that are plain. AC4 plants a live `sqlite_planted` trigger and an upper-case `TRIGGER` row through `writable_schema`. The test proves each trigger fires, then checks it is refused and the file is unchanged. AC5 covers the classifier. | OK |
| T5 / N1 | Foreign files, Rails-style included | `shape` puts the file in the Foreign class (3c), then checks for objects that are not plain (3d). `select_applied` runs only on a plain table (3e), and an unreadable table means Foreign. `all_known` checks names against `known_names`, which is built from the `Migration` list (3f). AC6 (a)–(e) cover these cases and leave each file byte-identical. | OK |
| T5b / N2, N3 | Inspection cannot modify the file | `read_only(true)`, `create_if_missing(false)`, no `journal_mode`, never `immutable`. | OK |
| N4 | sqlx defaults | I read the source of `sqlx-sqlite` 0.9.1, `options/mod.rs` `SqliteConnectOptions::new()`. The only pragma set by default is `foreign_keys = ON`, which does not write. `journal_mode`, `locking_mode`, `auto_vacuum` and `synchronous` are unset, `immutable` is `false`, and `optimize_on_close` is disabled. The PR body relied on tests alone; this confirms it. | OK |
| R1 | Undecodable `sqlite_schema` values | `row_of` maps any decode failure to the type `undecodable` with an empty name. Such a row is never plain, so the file is Tampered or Foreign. It never panics and the value is never echoed. | OK |
| R2 | AC4 not vacuous | `assert_trigger_is_live` runs on a copy of the file before `open`. | OK |
| R3 | Known names cover migration 1 | `hardening_tests.rs` `the_known_names_cover_every_object_of_migration_1`. | OK |
| T1 / S3 | Metacharacters, no cross-scope match | AC9 round-trips every value exactly, including through sync runs. AC10 shows `a%`, `a_`, `a` and `ab` stay separate, and that the `DROP TABLE` payload has no effect. | OK |
| T8 | Error text | Refusals contain only the quoted path and fixed phrases. A test checks that a planted view name is not echoed. Driver errors go through `quote`. | OK |
| — | SQL built from strings in non-test code | The inspection query is built by `sea-query` from the static `SqliteSchema` identifiers, with no SQL literal. | OK |

**Deviation reviewed (`declares_bookkeeping_columns`).** The Developer found that a failing
`SELECT "version", "name"` does not prove the columns exist. SQLite turns an unknown double-quoted name into a string
literal. The fix also requires the `schema_migrations` declaration to name all three columns. The deviation is sound
and only makes the check stricter. See S1 for how loosely it matches.

## Findings

### S1 (non-blocking, hygiene): the column check matches substrings

- **Where:** `crates/fogon-sqlite/src/inspect.rs:70-77`.
- **Issue:** `sql.contains("name")` is also true for a declaration that has no `name` column, for example a column
  called `rename_at` or a `-- name` comment. It cannot be exploited, for three reasons. First, step 3f still requires
  every object to have a known Fogón name, so a foreign application's file is refused anyway. Second, the only files
  that get through are crafted ones that already hold just Fogón's names. Third, crafting such a file needs write
  access to the user's own file, which is an accepted residual. The weakness only affects how precise the
  error message is.
- **Fix suggested (optional, later):** check the columns with SQLite's own parser instead of matching text, for example
  by selecting `name` from `pragma_table_info('schema_migrations')` through `sea-query`.

### S2 (non-blocking, process): scanners still missing in the CISO runtime

- This repeats FOGO-19 S5. The scanner results above come from the CI logs.

## Residual risk

Low. Fogón now writes only to an empty file or to one that holds exactly its own plain tables and indexes, and every
connection runs with `trusted_schema` off. Two risks remain, both accepted at design review:

- someone with write access to the user's own state file can reshape Fogón's tables or edit their rows;
- the gap between the inspection and the migration can be raced, which needs the same access.

Two items carry over to `sync`'s security review: path-encode `remote_id` in URLs, and apply FOGO-17 N4 to `home_repo`
before it reaches `git`.
