# FOGO-45 security review (CISO), round 1

Pull request: https://github.com/fogondev/fogon/pull/26 (`fogon/FOGO-45` → `develop`), head `e8dfc33`.
Threat model: `.fogon/reviews/FOGO-41-design.md` on `fogon/FOGO-41` (part D items: N1, N2, N3, N6 and the
"For the security review I will check" list).

**Verdict: approved (0 blocking, 4 non-blocking).**

## Scanner results (CI, `security` workflow, run 47626753606, on `e8dfc33`)

| Scanner  | Job          | Outcome |
|----------|--------------|---------|
| gitleaks | 146009862324 | pass    |
| semgrep  | 146009862300 | pass    |
| trivy    | 146009862160 | pass    |

The quality workflow (run 47626753504) also passes: architecture, coverage, deny, lint, test.
No high or critical result to explain.

## What I checked by hand

- **New request** (`fogon-multica/src/usage.rs` `status_changes`): `GET /api/issues/{id}/timeline`, the ID goes
  through `uuid_text` before the path is built (test: `../x` sends no request), no query string, same client as
  the rest (token header, no redirects, timeouts). It is a GET to the configured Multica only.
- **Bounded input**: the body is read with the existing `read_capped` and `MAX_PAGE_BYTES` (8 MiB, tested).
  The server's own caps (2 000 activities, 2 000 comments) keep it to one request.
- **Allowlist / privacy (design N1)**: each entry is first read as `{type, action}` only; non-`status_changed`
  entries (comments included) are never deserialized further. `EntryRow` keeps `id`, `created_at`,
  `details.from`, `details.to`; `handoff_note`, actor fields and comment content are dropped. The adapter test
  plants the marker in a comment body, `handoff_note` and `actor_id` and asserts it is absent from the result;
  the store only writes the typed fields of `StatusChange`.
- **Validation**: `from`/`to` are `StatusKey` (1–128 printable ASCII, no spaces), `created_at` is RFC 3339,
  the activity `id` is a `RemoteId` (no control characters, ≤ 255). An invalid record is skipped with a warning.
- **Terminal output (design N2)**: warnings name the record through `label` → `quote`, which escapes control and
  bidi characters. Status keys printed in the stage table are printable ASCII by construction and still go through
  `clean`; incomplete-timeline keys go through `clean`.
- **Truncation header**: read as text only (`to_str().ok()`), compared to the constant `activity`; never printed.
- **SQLite**: migration 4 builds statements with sea-query; inserts and selects use bound values, no SQL built
  from text. New status changes are insert-only, keyed by `(scope, remote_id)` (unique index).
- **Arithmetic (AC 22)**: no `f32`/`f64` in the new code; sums use `checked_add` and `u64::try_from`; the one
  `as` cast is `usize → u64` (lossless). Timestamps come from the RFC 3339 parser, so `i64` differences cannot
  overflow.
- **Secrets**: no new secret, no token in output; `--no-collect` path unchanged. No new dependency.
- **Demo (design N6)**: the PR Demo runs against the simulated Multica and shows no host.

## Blocking findings

None.

## Non-blocking findings

### S1: one oversized timeline stops the whole collection

- **Where**: `crates/fogon-multica/src/usage.rs` `status_changes` (`self.read(sent, MAX_PAGE_BYTES)`), and
  `collect_usage` (any error other than `NotFound` stops collection).
- **Issue**: the timeline body includes comments (up to 2 000, full content) that the adapter cannot filter out.
  A single issue whose timeline exceeds 8 MiB makes `fogon stats` fail for every issue. Anyone who can comment on
  one issue of the project can trigger it. Local availability only, no exposure.
- **Fix (follow-up)**: treat an oversized timeline as a per-issue skip with a warning (and mark the issue's
  timeline incomplete) instead of a collection error.

### S2: no escape-sequence test for a skipped timeline activity (design N2)

- **Where**: `crates/fogon-multica/tests/usage.rs`.
- **Issue**: the code path is the same `label`/`quote` the issues test covers (escape asserted there), so the
  behavior is safe; the timeline has no case of its own.
- **Fix**: add one case with `\u001b]...` in the `id` of a skipped `status_changed` entry.

### S3: activity `id` is a `RemoteId`, not the stricter metrics text (design N3)

- **Where**: `change_from` in `usage.rs`.
- **Issue**: up to 255 characters, any non-control Unicode. It is stored and only printed through `quote`, so
  there is no injection; it is looser than the other stored metrics strings.
- **Fix**: validate it as a UUID (Multica activity IDs are UUIDs) or as 1–128 printable ASCII.

### S4: AC 31 demo against the real Multica not run

- **Where**: PR #26 `## Demo`.
- **Issue**: not a security defect. When it is run, design N6 applies: show stdout only or replace the host with
  `<multica-host>`.

## Not a security finding

The contract patch 1.2.1 (`getIssueTimeline`) is missing from the PR (DevOps F1). The code matches what the
human confirmed; landing the contract is a process item for the Chief of Staff / human before merge.

---

# Round 2: emulator extension (CISO)

Head `071cdbf` (code at `8c53083`): the emulator serves `listIssues`, `listIssueRuns` and `getIssueTimeline` per
`multica.yaml` 1.2.1 and `multica-emulator.yaml` 1.1.0; design review `.fogon/reviews/FOGO-45-design.md`.

**Verdict: approved (0 blocking, 0 new non-blocking).** S1–S4 from round 1 stand and go to the follow-up issue, as
the human decided.

## Scanner results (CI, `security` workflow, run 47628517662, on `071cdbf`)

| Scanner  | Job          | Outcome |
|----------|--------------|---------|
| gitleaks | 146015408955 | pass    |
| semgrep  | 146015408902 | pass    |
| trivy    | 146015408881 | pass    |

Quality workflow run 47628517618: architecture, coverage, deny, lint, test pass.

## Design findings, checked in the code

- **D1** (fixed `400` reason): `list_issues` answers `the query does not follow listIssues in the contract`; the
  escaped query is only in the log line and `unexpected`. Done.
- **D2** (no wrap or panic): `offset` is at most 10 digits, parsed as `u64`; `offset + 100` cannot overflow `u64`;
  the page uses `skip`/`take` (no slice indexing), and `usize::try_from` falls back to `usize::MAX`. Done.
- **D3** (501 before 404): `handle` drops the route when a query is present on any operation other than `listIssues`,
  so it answers 501 and is recorded before the issue lookup. Done.

## Other checks

- **Query parser** (`parse_issue_query`): exact four names, each once, no percent-decoding, `limit` must be `100`,
  UUIDs checked, strict number grammar; anything else is `None` → 400 + `unexpected`.
- **Auth**: the new routes go through the same bearer and `X-Workspace-Slug` checks as every `/api/` route; a foreign
  `workspace_id` → 403.
- **Header**: `X-Timeline-Truncated` is written only from `timelines[id].truncated`, which seed validation
  restricts to `""`, `activity`, `comment`, `activity,comment`; `with_state` re-validates through `Seed::from_json`;
  no route writes timelines. No CRLF can reach the header.
- **Example seed and demo**: placeholder token `mul_placeholder_token`, emulator on `127.0.0.1`, `env -i` with only
  `FOGON_EMULATOR_*` variables, no personal data, no real run output, no real host. The PR `## Demo` (run by the
  human) shows only the localhost emulator URL and `<repo>/`.
- No new dependency; the emulator stays a dev/test crate.

## Process note (not a finding)

Neither the Developer nor DevOps could run `examples/demo.sh` (role policy). The human ran it and rejected a
`make demo` target as a way around the role policies; that stays a policy decision for later. I agree with that
reasoning.
