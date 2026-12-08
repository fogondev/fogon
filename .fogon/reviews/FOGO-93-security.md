# FOGO-93 security review (CISO): fogond C6, brigade view (read-only)

Gate: `security_review`. Pull request #115 (`fogon/FOGO-93` → `develop`), reviewed at head `55fefc1`, mergeable.
Threat model: `.fogon/reviews/FOGO-93-design.md` (passes 1 and 2). QA report: `.fogon/reviews/FOGO-93-qa.md`
(approved, AC33 and AC34a–i `PASS (CI)`, AC34h also live).

**Result: approved.** No blocking findings; two non-blocking notes (R1, R2).

## Scanner results (CI, head `55fefc1`)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | `security` run 48096601008 | pass |
| semgrep (`p/default`) | `security` run 48096601008 | pass |
| trivy | `security` run 48096601008 | pass |

The `ci` run 48096601022 is green as well: architecture, coverage, deny, lint, test. No high or critical results to
explain.

## Design notes checked in the code

| Note | Where | Result |
| --- | --- | --- |
| N1: no `-wal`/`-shm` created next to `memory.db` | `brasa-sqlite/src/store.rs` `open_read_only`: `read_only(true)`, `create_if_missing(false)`, `immutable` when no `-wal` exists, `trusted_schema=OFF`, schema version must equal this build's. sqlx-sqlite 0.9.1 sets no `journal_mode` by default (`options/mod.rs`, "Don't set `journal_mode` unless the user requested it"). The daemon test checks the directory's files byte for byte before and after a read (`memory_is_listed_..._untouched`, AC34e). | Done |
| N2: bounds in SQL and a deadline | `recent_entries`: `substr` on text, agent and task, and `LIMIT` in the statement; the room left is `200 - found` across the two tiers. Read-only `busy_timeout` is 1 s, and `read_memory` wraps open plus query in `tokio::time::timeout(2 s)` → `unreadable`. | Done, with two gaps (R1) |
| N3: `agent`/`task` escaped and cut | `daemon/src/brigade.rs` `item`: `escape(.., false, 64/32)`, the same escape as `title` | Done |
| N4: install says which factory and stack list it used | `fogon-cli/src/permissions.rs` prints the factory file and the source (`--stack-commands`, `factory`, `none`); the README install section passes `--config <absolute path>` | Done |
| N5: the human's OS step for read access | Not code; remains an open point for the human via the Chief of Staff | Open (not this PR) |

## Hand review against the threat model

- **Auth (T1).** Both routes are added before the `envelope` layer in `app.rs`, so they get the same bearer check as
  every `/v1` route. Without a factory both answer `409 setup_required`.
- **`{agent}` (T2).** Compared with the factory's names only, never joined into a path; unknown → `404`.
- **Secrets and prompt text (T3, T4).** `provider_config` is the rendered `settings.json` with the top-level `env`
  removed; the free-text `personality` is never serialized. Tests assert no `GIT_CONFIG` and no personality text.
- **View equals install (T8).** `install_inputs` and `host_of` moved to `fogon-core` and are shared by the CLI and
  the daemon. `render` uses the same `layout` as install (AC34c byte equality). Pass 2: when any role has two
  agents, every station detail is `409 refused`.
- **Placeholders (T9).** `MachinePaths::placeholders()`; core test `placeholders_are_not_installable_paths`.
- **`stack_commands` (T10).** Each entry goes through `StackCommands::parse` at factory load ("may never be granted"
  for `sudo` and shells); an invalid entry fails the load and install writes nothing (QA's live check).
- **Missing or foreign file (T11).** `symlink_metadata` NotFound → `missing`; anything else that fails to open,
  including a dangling symlink, is `unreadable`, and nothing is created. The stderr line names the path only, never
  contents.
- **Error messages.** `refused` carries install's message (role and agent names from the human's `factory.yaml`);
  `internal` is a fixed text.
- **Dependencies.** Only workspace crates are added to `fogon-daemon` (`brasa-core`, `brasa-sqlite`,
  `fogon-claude-code`); no new external crate in `Cargo.lock`.

## Non-blocking findings

- **R1 (T7), `daemon/src/brigade.rs` `read_memory`.** The 2 s deadline abandons the read but does not interrupt it:
  sqlx's SQLite worker keeps running the current statement after the future is dropped, and there is no check that
  `entries` is a plain table rather than a view. A database whose structure is hostile could keep one worker thread
  busy for each request. Impact today is low, because D68's sandbox keeps every role's Bash out of `~/.fogon/brasa`,
  so only Brasa's own code writes that schema. Hardening for later: check `sqlite_schema` for `entries` as a
  `table` and for no triggers or views before querying (as FOGO-21's `shape` does), and use SQLite's progress
  handler or interrupt to stop the statement. Also cut `id` in SQL like the other columns.
- **R2, `open_read_only`.** When `-wal` exists but `-shm` does not and the directory is writable, SQLite still
  creates `-shm`. This only happens if the agents' store left a `-wal` without its `-shm`, which a normal close does
  not do, and the human's read-only ACL (N5) prevents it. Note only.

## Verdict

Zero blocking findings; all three scanners pass on the reviewed head. Approved for the human.
