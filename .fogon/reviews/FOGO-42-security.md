# FOGO-42 security review (CISO), round 1

Pull request: #21 (`fogon/FOGO-42` → `develop`), head `d4fb541`. Threat model: `.fogon/reviews/FOGO-41-design.md`
on `fogon/FOGO-41`.

**Verdict: approved (0 blocking, 2 non-blocking).**

## Scanners (CI, `security` workflow run 47619959257, head `d4fb541`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | pass: no leaks found |
| semgrep (`p/default`) | pass: 334 rules on 206 files, 0 findings |
| trivy (fs, HIGH/CRITICAL) | pass: clean |

The other required checks (lint, test, coverage, deny, architecture, run 47619959249) pass too.

## Checks promised at design review

1. **Field allowlist and private-content marker (AC 7, N1)**: done. `IssueRow`, `RunRow` and `UsageRow` in
   `crates/fogon-multica/src/usage.rs` name only the contract fields; records are read one at a time as `RawValue`.
   The marker is planted in issue `title`/`description` and run `result`/`attribution`/`trigger_summary`
   (`crates/fogon-multica/tests/usage.rs`, `crates/fogon-cli/tests/stats.rs`), and the CLI test checks the database
   files do not contain it.
2. **Values sent to Multica (N5)**: the issue and project IDs pass `uuid_text` before use, the workspace ID is
   validated as a UUID before it is cached, `limit`/`offset` are integers. Page cap 1 000 and the 8 MiB streamed cap
   per response are enforced. The query is still built by `format!`, not a URL builder (see S1).
3. **Server text on the terminal (N2)**: warnings name a record through `quote` (control and bidi characters
   escaped, length capped) or by position; the 404 warning prints an ID that already passed the UUID check. A test
   plants an escape in a skipped record's ID and asserts no `ESC` reaches the warning. Stored texts (provider,
   model, statuses) are 1–128 printable ASCII; issue keys match `^[A-Z][A-Z0-9]*-[0-9]+$`.
4. **No floats, no wrapping casts (AC 22)**: none in the new code. Token counts are `u64` checked to fit in `i64`
   before storage, sums are checked, and the database values are converted back with `u64::try_from`.
5. **Token and host**: the token goes only through the existing adapter (`call`); no new output prints it. The
   Demo shows a loopback address only (N6 applies to the last sub-issue's Demo, not this one).

Also checked: N4 (a run whose `issue_id` differs from the fetched issue is skipped with a warning); every SQL
statement goes through `sea_query` with bound values (`build_sqlx`); `--since`/`--until` parsing is bounded (at most
6 digits, 1 h to 3 650 days) and echoes user text escaped; no new dependency; no `unsafe`, no subprocess.

## Blocking findings

None.

## Non-blocking findings

### S1: one malformed issue ID aborts the whole collection

- **Where**: `crates/fogon-multica/src/usage.rs` `issue_from` (`RemoteId::new(row.id)`) and `runs` (`uuid_text`).
- **Issue**: an issue ID that is printable but not a UUID passes `issue_from`, then `runs()` rejects it with
  `UnexpectedResponse`, which `collect_usage` propagates as a fatal error. A single bad record from the server stops
  every collection (availability of the metrics only; nothing is sent and no server text is printed).
- **Fix**: validate the issue `id` as a UUID in `issue_from`, so the record is skipped with a warning like any other
  invalid record. Can go in part B.

### S2: query string built by concatenation

- **Where**: `crates/fogon-multica/src/usage.rs` `UsageSource::issues`.
- **Issue**: N5 asked for the URL builder. Every interpolated value is a validated UUID or an integer, so there is no
  injection today; the risk is a future parameter added the same way without validation.
- **Fix**: build the query with `reqwest`'s query encoder (`RequestBuilder::query`) when the
  adapter is next touched.

## Not a security matter

The PR is about 1 700 production lines against the 780 estimate and the 800 guideline. The Developer says so in
the PR and DevOps left it to this gate; it does not change the security assessment. The size decision belongs to the
Chief of Staff and the human.
