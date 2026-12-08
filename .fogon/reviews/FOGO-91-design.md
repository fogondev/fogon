# FOGO-91 design review (CISO)

## Pass 1: head `5fac10b` (`fogon/FOGO-91`): **approved**

Reviewed `git diff origin/develop...5fac10b`: `.fogon/specs/FOGO-91.md` (new), `.fogon/specs/FOGO-85.md` (C4 status
rule, AC28 pointer, C4 row) and `.fogon/contracts/fogond.yaml` (descriptions of `/v1/activity`, `/v1/stats`,
`ActivityRun`, `StatsDocument`, `issue.added`; version stays `1.1.0`). Checked against `develop` (`5776c55`):
`metric_runs` schema (migrations), run row id generation (`store.rs`, `Uuid::now_v7`), `parse_rfc3339`, the
collector's timestamp parsing (`fogon-multica/src/usage.rs`) and the current `fogon stats` JSON.

### Carried notes

| Note | Where it is now | Verdict |
| --- | --- | --- |
| FOGO-90 N4 / P5: the board read grows with history | Issue scope and ACs (AC28c, AC28d); spec "3. Bounded board read" | carried, in scope |
| FOGO-85 design notes | None aimed at C4 | n/a |

### Threat model

Assets: the run history (issue titles, agent and project names, token counts), the daemon's availability and the
collector's cycle cost, the state file shared with the CLI. Trust boundary: the local HTTP client holding the bearer
token (C1's envelope: token, `Host`, `Origin`); upstream data stored by the collector (orchestrator-supplied, already
parsed and bounded at collection).

| Asset / input | Threat | How the spec handles it | Verdict |
| --- | --- | --- | --- |
| Activity parameters | SQL injection, parser abuse | Read as text; fixed patterns (`Name`, issue key, enum, RFC 3339, decimal 1–200); `sea-query` placeholders only | ok |
| Cursor | Injection, forged position, oversize | Full anchored regex before any parse (≤55 chars), row id only bound as a parameter; a forged position only selects rows the holder may already read | ok |
| Cursor domain vs stored data | Server emits a cursor it then rejects (paging stuck) | `created_at` is `NOT NULL` big integer from `parse_rfc3339` (0 to 15 digits); row ids are `now_v7` | ok (N1) |
| Error messages | Reflected value, data leak | Fixed message per parameter, value never echoed (AC27d); `500` uses C2's fixed message | ok |
| Activity data served | Untrusted text (titles) to the UI | Titles from C2's `IssueTitle`, escaped and cut; `x-fogon-untrusted` unchanged; `description` built from `Role::id()` and the key | ok |
| Project scope | Runs of projects outside `factory.yaml` | Always filtered by the factory's projects (AC27c) | ok (N2) |
| Per-request cost | Local DoS via `status` filter or long stats period | `limit` ≤200, indexed keyset; stats as costly as `fogon stats`, token holders only | ok (N3) |
| Stats document | Secrets or upstream text served | Same document as `fogon stats --json` (no titles); collector warnings not served; AC14 body scan covers both routes | ok |
| Collector cost (N4) | Unbounded growth per cycle and in C3's snapshot | 24-hour window plus live work and each agent's latest run, two new indexes (AC28c, AC28d) | ok |
| Bounded read edge cases | Missed events | Reopened issue comes back as `issue.added` (upsert, in contract); final run without `completed_at` outside the window gives no `run.finished`: availability of a UI hint only, named and accepted | ok |
| Setup mode, auth | Unauthenticated access | Both routes behind the envelope; `409 setup_required` | ok |
| New dependencies | Supply chain | None; `fogon-daemon` does not depend on `fogon-cli` (AC28 runs the built binary) | ok |

### Non-blocking notes (I will check them at `security_review`)

- **N1 (cursor domain).** The cursor regex is safe only because every stored `created_at` is 0 to 15 digits and
  every row id is a v7 UUID. Add one adapter or core test that encodes the cursor of a row at `created_at = 0` and at
  the largest value `parse_rfc3339` returns (9999-12-31T23:59:59.999Z), and that the parser accepts both. Encoding
  must never produce a value the parser refuses.
- **N2 (empty sets are not "no filter").** `agents: Some(vec![])` (a factory agent with no mapped remote id) and
  `projects: vec![]` must return an empty page, never every run. Avoid treating an empty list as "filter absent" in
  the SQL builder. Add both cases to AC27c's tests.
- **N3 (cost).** `status=waiting_on_you` or `completed` on a long history scans the keyset order with a correlated
  `NOT EXISTS` until it finds `limit + 1` matches. That is acceptable for a local token holder. Confirm the query
  plan uses `idx_metric_runs_scope_issue_created` for the subquery (an `EXPLAIN QUERY PLAN` assertion or a comment
  in the PR). The stats endpoint's read must not hold a write lock that blocks the collector past its busy timeout.
- **N4 (query decoding).** Percent-decode each parameter once, then validate the decoded value, then use exactly
  that value. Validating one form and using another is the classic bypass. Note that an unencoded `+` in an offset
  decodes to a space and gives `400`. That is fine, but the demo and tests should send `%2B`.
- **N5 (arithmetic).** `duration_seconds` and `now - 7 days` use checked or saturating `i64` arithmetic. With
  today's bounds they cannot overflow, but a panic in a handler must not be reachable from stored data.

### Scanners

Not applicable at design review. The `security` workflow runs on the implementation pull request.

### At security_review I will check in the code

- The SQL `status` form agrees with core's `activity_status` (AC27c), and no filter value is formatted into SQL.
- The 24-hour window and the `limit + 1` bound on the exact lines that apply them, not only in the tests.
- Notes N1 to N5.
