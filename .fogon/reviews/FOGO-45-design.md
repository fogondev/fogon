# FOGO-45 design review (CISO), round 1

Spec: `.fogon/specs/FOGO-45.md` and `.fogon/contracts/multica-emulator.yaml` 1.1.0 at `5df933f` on `fogon/FOGO-45`;
`.fogon/contracts/multica.yaml` 1.2.1 at `a51b543` (by the human). The `fogon stats` code in PR #26 already passed
`security_review` (`.fogon/reviews/FOGO-45-security.md`); this review covers only the emulator extension.

**Verdict: approved (0 blocking, 3 non-blocking).**

## Threat model

- **What it is**: `fogon-multica-emulator` is a dev/test tool, bound to `127.0.0.1`, with in-memory state from a seed
  file. Three new read-only routes; no write route, no new dependency, no state change in `fogon`.
- **Assets**: the placeholder token (never in a response, log, state dump or stderr; unchanged); the developer's
  terminal and the emulator log; the real Multica, which the demo must never reach; the public PR (the demo output
  is published).
- **Inputs**: the seed (trusted author, validated, all problems reported, token never printed); the request path
  (existing escaping); the `listIssues` query string, the first query the emulator parses (untrusted client).
- **Trust boundaries**: client → emulator (localhost); seed file → emulator state; emulator response → the real
  `fogon-multica` adapter (which validates as against the real Multica).
- **Abuse cases considered**:
  - Query parsing: exact four parameters, each once, strict value grammar, no percent-decoding, `offset` bounded to
    10 digits, anything else `400` and recorded in `unexpected`, escaped `\xNN` in the log. Handled.
  - Header injection through `X-Timeline-Truncated`: value only from a four-value seed enum. Handled.
  - Legacy timeline parameters (`limit`, `before`, ...) and any query on the other routes: `501`, recorded. Handled.
  - Workspace isolation: another `workspace_id` → `403`; auth and `X-Workspace-Slug` required as on every `/api/`
    route. Handled.
  - The demo reaching the real Multica or publishing its host (FOGO-41 N6): the real-Multica demo is replaced by
    the emulator demo under `env -i` with only `FOGON_EMULATOR_*` variables and temporary state. Handled, and it
    removes the N6 risk.
  - Personal data in the published demo: the spec forbids real `result`, `attribution` or e-mail in the example
    seed. Handled.
  - Resource exhaustion: responses are built from the seed only; the 64-connection limit is unchanged; the seed is
    authored by the developer. Accepted.
- **Acceptance criteria**: E3 (malformed query → 400 + `unexpected`, foreign workspace → 403), E5 (header from the
  enum, `?limit` → 501), E7 (seed validation, token in no line) and E9 (`unexpected` empty in the e2e run) cover the
  security-relevant behavior.

## Blocking findings

None.

## Non-blocking findings

### D1: the `400` body for a malformed query must not echo the query

- **Where**: spec "Behavior" › `listIssues`; contract description ("Every response of 400 or above carries
  `{"error": "<reason>"}`").
- **Issue**: the spec says how the query is escaped in the log and `unexpected`, not what the `error` reason says.
  Echoing the raw query back would reflect client text in a JSON body (and in the adapter's error path).
- **Fix**: use a fixed reason (for example `invalid query for listIssues`); the escaped query goes only to the log
  and `unexpected`.

### D2: slice the issues with checked arithmetic

- **Where**: spec "Behavior" › `listIssues` (`[offset, offset + 100)`, `has_more` is `offset + 100 < total`).
- **Issue**: 10 digits fit in `u64`, but `offset` parsed into `usize` and `offset + 100` must not wrap or panic on
  any target.
- **Fix**: parse into `u64`, compare with `checked_add`/`saturating_add`, and treat an offset past the end as an
  empty page (no panic on `slice[offset..]`). One test with `offset=9999999999`.

### D3: order of checks on the issue sub-routes

- **Where**: spec "Behavior" › `listIssueRuns` / `getIssueTimeline` (unknown ID → 404; any query → 501).
- **Issue**: the spec does not say which comes first. If the 404 check runs first, a query against an unknown ID
  would not be recorded in `unexpected`, and a contract violation by the adapter could go unnoticed in tests.
- **Fix**: check the query first (501, recorded), then the ID, as every other FOGO-31 route does.

## What I will check at `security_review`

1. The query parser: no percent-decoding, strict grammar, bounded `offset`, escaped in logs, fixed `400` reason (D1),
   no panic at the edges (D2).
2. `X-Timeline-Truncated` is set only from the validated enum.
3. Auth and workspace checks on the three new routes; 501-before-404 (D3).
4. The example seed and the PR `## Demo`: placeholder token only, no personal data, no real host, no real run output.
5. E7: seed errors name the JSON path and never the token.
