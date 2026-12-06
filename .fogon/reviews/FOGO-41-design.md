# FOGO-41 design review (CISO), round 1

Spec: `.fogon/specs/FOGO-41.md` and `.fogon/contracts/multica.yaml` 1.2.0 at `6841e8c` on `fogon/FOGO-41`.
Code read: `crates/fogon-multica/src/lib.rs` (`get`, `read_capped`, `unreachable`, `parse`) on `develop`.

**Verdict: approved (0 blocking, 6 non-blocking).** The design reads only what it needs, keeps private content out of
the state by construction (typed structs, field allowlist, AC 7), adds no host, no write request and no dependency,
and bounds every response. The non-blocking findings below should be folded into the sub-issues they name; I will
check them at `security_review`.

## Threat model

- **Assets**: the Multica token; the privacy of run content (agent output, prompts, PR URLs, work directories,
  member names and e-mails in `attribution`, comments and `handoff_note` in the timeline); the integrity of the
  state file; the developer's terminal.
- **Inputs**: Multica responses of three new GET endpoints (untrusted: a buggy or compromised server, or an agent
  that writes into fields Multica echoes); `factory.yaml` `providers`/`pricing` (trusted, the user's own file);
  `fogon stats` arguments.
- **Trust boundaries**: Multica → `fogon-multica` (deserialize, validate, cap); `fogon-core` → stdout/stderr
  (terminal); `fogon-core` → SQLite state file.
- **Data stored**: issue IDs and keys, statuses, run IDs, agent IDs, role names, provider/model names, token counts,
  timestamps. No content, no identities. Same file permissions as today (FOGO-21).
- **Secrets**: only the existing token, through the existing adapter (sensitive header, no redirects, no proxy for
  plain-HTTP loopback, transport errors never formatted, error bodies never echoed). `--no-collect` does not read it.
- **Abuse cases considered**: private content reaching the state or the output (handled: decision 2, AC 7); terminal
  escape injection through stored text (handled: AC 8, AC 16); memory/time exhaustion by large or endless responses
  (handled: streaming 8 MiB cap, 1 000-page cap, existing 10 s request timeout); path injection through IDs used in
  URLs (handled: UUID validation before sending); token leak in output (handled: AC 10, existing rule); data leaving
  the machine (handled: GETs to the configured Multica only, D50 local layer); integer overflow and float rounding in
  cost (handled: `u128` math, checked sums, no floats, AC 22).

## Blocking findings

None.

## Non-blocking findings

### N1: the privacy marker test covers runs only (parts A and D)

- **Where**: AC 7; contract `listIssues` and `getIssueTimeline`.
- **Issue**: AC 7 plants the marker in run `result`, `attribution` and `trigger_summary`. The issue list (titles,
  descriptions) and the timeline (comment bodies, `handoff_note`, actors) carry the same kind of private content and
  rely on the same control, with no test.
- **Fix**: in A, also plant the marker in the issue list's `title` and `description`; in D, in a timeline comment
  entry, an activity's `handoff_note` and actor fields. The marker must appear nowhere in the database file.

### N2: warnings print server-controlled text outside the sanitizing renderer (parts A and D)

- **Where**: "Error cases" (invalid record → "warning with its Multica ID"; 404 → "skip the issue with a warning");
  AC 8, AC 16.
- **Issue**: AC 16 sanitizes the report renderer only. A record is skipped precisely because a value failed
  validation, and its Multica ID may itself be the invalid value (a run `id` that is not a UUID, a timeline `id`,
  which the contract types as free text). Printed raw on stderr, it can carry ANSI/OSC escapes to the terminal.
- **Fix**: warnings name a record only by a validated value (UUID, or the issue key once validated), or pass any
  server text through the same control-character replacement as AC 16. Add one AC 8 case with an escape sequence in
  the ID of the skipped record.

### N3: timeline activity `id` has no validation rule (part D)

- **Where**: contract `TimelineEntry.id` (`type: string`); "Domain values" (not listed); `metric_status_changes`
  unique key.
- **Issue**: it is stored as a natural key and named in warnings, but unlike every other stored string it has no
  length or charset rule.
- **Fix**: validate it as a UUID if the server source (the `x-fogon-verify` check) confirms it is one, else as the
  other validated text values (1–128 printable ASCII, no spaces).

### N4: a run returned under another issue can overwrite or move rows (part A)

- **Where**: decision 3 (upserts keyed by run ID); `TaskRun.issue_id`.
- **Issue**: `/api/issues/{X}/task-runs` may return a run whose `issue_id` is Y, or a run ID already stored under Y.
  The upsert would then re-attribute that run's tokens. Integrity of the metrics only, no exposure.
- **Fix**: skip (with a warning, see N2) any run whose `issue_id` differs from the issue being fetched.

### N5: workspace `id` used in the query string (part A)

- **Where**: `listIssues` parameter `workspace_id`; "Adapters" (read from `GET /api/workspaces`).
- **Issue**: this is a new server value placed into a request URL. The existing rule validates path IDs, not this
  one.
- **Fix**: validate it as a UUID before use, and build the query with the URL builder (encoded), not string
  concatenation. Same for `project_id` and `offset`.

### N6: the Demo against the brigade's real Multica must not publish the host (AC 31)

- **Where**: AC 31; "`fogon stats` (CLI)" (prints the Multica host on stderr).
- **Issue**: the last sub-issue's `## Demo` runs against the human's self-hosted Multica, and the pull request is
  public. The host line would publish the private server's address (the project rule is to never write its URL into
  git).
- **Fix**: in that Demo, show stdout only, or replace the host with `<multica-host>`. Say so in AC 31.

## What I accept as is

- Field allowlist (decision 2) and typed deserialization with unknown fields ignored.
- Caps: 8 MiB streamed per response (the existing `read_capped` stops at the cap and checks `Content-Length`),
  1 000 pages per project, existing timeouts, redirects disabled.
- Role mapping through `agents.remote_id`; `unmapped` as `NULL`.
- Integer micro-USD money, checked `u64` sums, error on overflow; billing default `api`, labeled as an estimate.
- Prices are a local table, never fetched (no new host).
- No new production dependency; RFC 3339 and decimal parsing in core. I do not ask for a crate.
- The `x-fogon-verify` process: confirm against server source, ask for a 1.2.1 patch instead of guessing.

## For the security review I will check

1. AC 7 (and N1) marker tests exist for every endpoint in the pull request, and the DTOs declare only the allowlisted
   fields.
2. Every path and query value sent to Multica is a validated UUID or a constant (N5), and the page cap is enforced.
3. Every stderr/stdout line that can contain server text goes through control-character replacement (AC 16, N2).
4. No `f32`/`f64` in the new `metrics` and DTO code (AC 22); no `as` casts that can wrap token counts or costs.
5. The token is not read with `--no-collect` and appears in no output, and the Demo does not publish the host (N6).
