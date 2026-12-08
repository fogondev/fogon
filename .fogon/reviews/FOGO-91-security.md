# FOGO-91 security review (CISO)

## Pass 1: PR #108, head `719fee1`: **approved**

Inputs: QA report pass 2 (`.fogon/reviews/FOGO-91-qa.md`, imported from QA's verdict attachment; one file, name and
size checked, no evidence files), `gh pr diff 108` (35 files) and the threat model and notes N1 to N5 in
`.fogon/reviews/FOGO-91-design.md`.

### Scanners (CI, `security` workflow, run 48002445830 on `719fee1`)

| Scanner | Job | Result | Notes |
| --- | --- | --- | --- |
| semgrep `p/default` | 147260588167 | pass | |
| trivy | 147260588233 | pass | |
| gitleaks | 147260587926 | **fail**, explained | See below |

**gitleaks, explained.** The workflow runs `gitleaks git` on a checkout with `fetch-depth: 0`, which fetches every
branch. gitleaks then scans the history of all of them. The finding named on the issue is the fake PEM fixture in
commit `c65a9f1` (`crates/fogon-core/src/shared/domain/untrusted.rs:164`). I checked that this commit is reachable
only from `origin/fogon/FOGO-96`, not from this PR's head nor from `develop`. My sandbox cannot write the `gh` log
cache, so I could not read the job log myself. Instead I grepped every added line of `origin/develop...719fee1` for
private-key headers, GitHub, Anthropic, AWS and Slack token forms, and `password`/`secret`/`token` assignments. Nothing
matched. This PR adds no secret. PR #110 fixes the fixture. The check must be green, after a rebase on `develop`,
before merge (S2).

The CI checks `test` and `coverage` on `719fee1` were still pending at review time. On `ce85d3d`, which has the same
code, run 48001309350 passed them, and so did lint, architecture and deny.

### Diff against the threat model

| Area | Code | Verdict |
| --- | --- | --- |
| Envelope | `app.rs:86-92`: both routes are added before `.layer(envelope)`, so the token, `Host` and `Origin` checks apply. Setup mode returns `409` before the query is read | ok |
| Query decoding (N4) | `Query<Vec<(String, String)>>` decodes each pair once. `query.rs` validates the decoded text and uses that same text. The extractor's rejection maps to the contract's `400` (`app.rs` `Params`). Test `the_query_is_decoded_once_into_ordered_pairs` covers `%2B`, `+` and `%25` | ok |
| Parameter validation | `query.rs:26-95`. Issue key pattern by hand, `Name`, enum, `parse_rfc3339`, limit at most 3 digits in 1..=200, cursor checked in full (`ActivityCursor::parse`: `v1.`, 1 to 15 digits, lowercase v7 UUID) before any number is parsed. Every error message is a fixed `&'static str` | ok |
| SQL | `fogon-sqlite/src/activity.rs`. Every value goes through `bind`. Only these are put into the statement text: fixed fragments, `?` lists, and the constants `FINAL_RUN` and `CLOSED_STATUSES` | ok |
| Status agreement | `status_clause` matches `activity_status` case by case (in flight, then latest and waiting, then completed, then failed). AC27c tests the agreement | ok |
| Empty sets (N2) | `activity.rs:196`: an empty project or agent list returns no rows. Core returns an empty page for an unknown agent name. Tests in `tests/activity.rs:302-310` | ok |
| Bounds (limit) | `MAX_LIMIT = 200` (`query.rs:14`). `LIMIT ?` binds `limit + 1` (`activity.rs:182-185`). Core truncates to `limit` (`application/activity.rs:109-110`). Token sums are read in chunks of 400 ids | ok |
| Bounds (window, N4) | `service.rs` `window_start = now.saturating_sub(BOARD_WINDOW_MILLIS)` (24 h). It is used for both `board` and `board_timelines` in `service_board` and `service_snapshot`. `fogon stats` and `/v1/stats` keep the full `timelines` | ok |
| Cursor domain (N1) | `ActivityCursor::new` clamps to `0..=999_999_999_999_999`, so an emitted cursor always parses. Row ids come only from `Uuid::now_v7` (`store.rs:179`). Test `ac27b_the_cursor_round_trips_at_the_edges` covers 0 and 9999-12-31T23:59:59.999Z | ok |
| Arithmetic (N5) | `duration_seconds` uses `checked_sub` and `u64::try_from`. Both defaults use `saturating_sub` | ok |
| Query plan (N3) | `tests/activity.rs:597-620`: an `EXPLAIN QUERY PLAN` assertion shows both new indexes in use. Stats and activity only read, so they take no write lock against the collector | ok (S1) |
| Error leakage | Every store error maps to `500 internal`, "the state could not be read". `corrupt(...)` details never reach a body | ok |
| Data served | Titles go through `IssueTitle` (escaped again on read). `description` comes from `Role::id()` or `unmapped` plus the key. The stats `collection` holds only the six counters (`stats.rs:104-121`). Collector warnings are not served | ok |
| Gates and tests | Migration 6 adds indexes only. The changed tests only add the new version and the window argument (`Timestamp(0)`, the whole history), so no assertion was weakened. No new dependency | ok |

### Non-blocking findings

- **S1 (cost, hygiene).** The bounded board read limits what is loaded and kept in the snapshot, which was N4's concern.
  The statement itself still scans every run of the scope each cycle. `latest` is a `ROW_NUMBER()` partitioned by
  `remote_agent_id`, which has no index. In `live`, `OR COALESCE(...) >= ?2` cannot use an index either. That is
  CPU work in SQLite that grows with history, not memory or snapshot size, and it is not exploitable. If the state
  grows large, add an index on `(scope, remote_agent_id, created_at, id)` and split the `OR` into a `UNION`.
- **S2 (merge gate).** `gitleaks` is red because of FOGO-96's fixture. Rebase on `develop` after PR #110 merges. The
  check must be green before #108 is merged.

### Design notes N1 to N5

All five are done in the code and tested (table above).
