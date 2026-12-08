# FOGO-91: fogond C4 — activity, stats, and a bounded collector read

Part C4 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("5. Activity and stats"), the contract
`.fogon/contracts/fogond.yaml` (operations with `x-fogon-part: C4`, schemas `ActivityRun`, `StatsDocument`, `Run`,
`IssueRef`, `Tokens`) and ADR 0015 (accepted, D58). This file does not repeat them. It records how C4 fits what C1 to
C3 actually built on `develop` (checked at `5776c55`, 2026-12-08), the decisions the parent spec left open, and the
finding this part carries (FOGO-90 N4). Where this file and FOGO-85 differ, this file is the newer one, and FOGO-85 is
updated in the same PR.

## Problem

The desktop app's activity screen lists past runs and shows usage stats. The daemon serves neither yet: the runs are
only reachable through the board (current work) and the stats only through `fogon stats`. Separately, every collector
cycle reads every issue and run the state has ever stored (FOGO-90 design review N4), so its cost and C3's snapshot
grow with history instead of with live work.

## Scope

Three behaviors, each with its own ACs (one PR; see "Size estimate"):

1. **Activity** (`GET /v1/activity`): every stored run of the factory's projects, newest first, with filters and a
   cursor, read one page at a time from the state.
2. **Stats** (`GET /v1/stats`): the `fogon.stats/v1` document. Its type moves from `fogon-cli/src/stats.rs` into
   `fogon-core`; `fogon stats --json` prints the same bytes as before.
3. **Bounded board read (N4)**: the board read the collector, `/v1/service` and `/v1/kitchen/state` use loads only
   what is live plus the last 24 hours, not the whole history.

## Non-goals

- Anything outside these endpoints and the board read: the event stream and kitchen state (C3, merged) keep their
  rules, except the one edge case named in "Bounded board read".
- No change to `fogon stats` text output, options or exit codes, and no change to what it reads (it keeps the full
  history; only the board read is bounded).
- No new event type. Activity is a read model; a client refreshes it on `run.started` / `run.finished`.
- No new production dependency (see "New production dependencies").

## What C1 to C3 built that C4 builds on

| Built | Where | What C4 does with it |
| --- | --- | --- |
| `App { engine: Option<Arc<Engine>> }`, `failure(status, code, message)`, `envelope` | `fogon-daemon/src/app.rs` | Both routes sit behind the envelope; setup mode (`engine: None`) answers `409 setup_required` |
| `Engine::cycle` discards the `CollectSummary` (`Ok(_)`) | `fogon-daemon/src/engine.rs` | Keeps the last successful cycle's summary for the stats `collection` object |
| Gates from `EmbeddedBrigadePack.workflow_template()` in `main.rs` | `fogon-daemon/src/main.rs` | The engine also keeps the template's `StageRules` inputs and the factory's `CostRules`, built once at start |
| `usage_report(store, scope, since, until, &ReportRules)` and `render_json` building a `serde_json::Value` with `json!` | `fogon-core/.../report.rs`, `fogon-cli/src/stats.rs` | The document type moves to core; `usage_report` itself is unchanged |
| `BoardRun { id, role, tokens, ... }`, `RunView`, `IssueRef`, `run_view`, `issue_ref`, `RunTokens::counted` | `fogon-core/.../board.rs`, `events.rs` | An activity row is an `IssueRef` plus a `RunView` plus three derived fields; no second definition of a run |
| `scope_tokens` (saturating sums, negatives as 0, one grouped read; FOGO-90 N3) | `fogon-sqlite/src/metrics.rs` | Generalized to take the set of run row ids it sums, so a page sums only its own runs |
| `metric_runs.id` is a local UUID v7, never rewritten; `idx_metric_runs_scope_started` only | `fogon-sqlite` store and migration 3 | The cursor uses `(created_at, id)`; migration 6 adds the indexes paging and the bounded read need |
| `service_board` / `service_snapshot` read `store.board(scope)` and `store.timelines(scope)` (everything) | `fogon-core/.../service.rs` | Both read through the bounded board read instead |
| Contract test per part (`the_routes_of_part_c3_are_the_contracts`) | `fogon-daemon/tests/api.rs` | C4 adds the same test for `C4` |
| `serde_json` without `preserve_order` (no `indexmap` in the tree) | workspace `Cargo.toml` | `json!` objects print their keys sorted; the moved type must print the same order (see "Stats") |

## Behavior

### 1. Activity

#### The row (core)

`ActivityRun` (core, `metrics::domain`) = the run's `IssueRef`, its `RunView` (the contract's `Run`, built by the same
`run_view` C3 uses) and:

- `description`: `<role> on <issue key>`, where `<role>` is `Role::id()` or `unmapped` (the stats report's
  `UNMAPPED_ROLE`) when the run has no role.
- `activity_status`, first match wins:
  1. `running` when the run is in flight (`RunStatus::in_flight()`: anything but `completed`, `failed`, `cancelled`;
     `queued` and `dispatched` runs count as running here, as FOGO-85 says).
  2. `waiting_on_you` when the run is the **latest run of its issue** (largest `(created_at, row id)`) and the issue's
     status is `ready_for_human` or `blocked`. Only the latest run: it is the one that handed the issue to the human.
     Marking every earlier final run of that issue too (FOGO-85's wording) would show the Architect's and the
     Developer's finished runs as waiting on the human. This narrows FOGO-85, which is updated.
  3. `completed` when the run's status is `completed`.
  4. `failed` otherwise (`failed` and `cancelled`; the contract's enum has no `cancelled`, and the run's own `status`
     field still says `cancelled`).
- `duration_seconds`: for a final run with `started_at` and `completed_at`, `completed_at - started_at`; for a run in
  flight with `started_at`, `now - started_at`; whole seconds, rounded down; `null` when the needed times are missing
  or the result would be negative (clock skew in the orchestrator's data).

`activity_status` and `duration_seconds` are pure functions in core, tested with fixtures.

#### The query (core types, sqlite read)

`ActivityQuery` (core): `agents: Option<Vec<RemoteId>>` (the remote ids of the named agent), `issue: Option<IssueKey>`,
`status: Option<ActivityStatus>`, `since`, `until: Option<Timestamp>`, `projects: Vec<RemoteId>` (the factory's),
`after: Option<ActivityCursor>`, `limit` (1 to 200).

New port method `MetricsStore::activity(scope, &ActivityQuery) -> Result<Vec<ActivityRecord>, StateError>`: at most
`limit + 1` records (the extra one only tells that there is a next page), newest first. An `ActivityRecord` is the
run as a `BoardRun`, its row id, its issue (key, title, status, project remote id) and whether it is the latest run of
its issue. One read for the runs (with their issue joined), one grouped read for the tokens of exactly those runs
(the generalized `scope_tokens`); never a query per run.

The read, in `fogon-sqlite`:

- **Order:** `metric_runs.created_at` descending, then `metric_runs.id` descending. `created_at` never changes for a
  run (the orchestrator sets it once), unlike `started_at`, so a run never moves between pages. `id` is unique, so the
  order is total.
- **Cursor:** keyset. With `after = (c, i)`, only rows with `created_at < c`, or `created_at = c` and `id < i`.
- **Filters**, all combined with AND:
  - always: `scope`, and the issue's `remote_project_id` in `projects` (runs of issues of a project no longer in
    `factory.yaml` are left out, as the board leaves them out);
  - `agents`: `remote_agent_id` in the list;
  - `issue`: the issue's `issue_key` equals it;
  - `since` / `until`: `created_at >= since`, `created_at < until` (the run's creation, the same key as the order; the
    stats report uses `started_at` else `created_at`, so a run created before `since` that started after it is in
    the stats period but not in the activity range; the contract says so);
  - `status`: the SQL form of the rule above, so that a page of `status=waiting_on_you` is exactly the rows whose
    computed status is `waiting_on_you` (AC27c checks the two agree). "Latest run of its issue" is `NOT EXISTS` a run
    of the same scope and issue with a larger `(created_at, id)`.
- **Indexes (migration 6, `add_activity_indexes`):** `idx_metric_runs_scope_created` on
  `(scope, created_at, id)` for the order and the cursor, and `idx_metric_runs_scope_issue_created` on
  `(scope, remote_issue_id, created_at, id)` for "latest of its issue" and the bounded board read. Indexes only: no
  table or column changes.

Paging guarantee: a client that pages from the first page to the end, while new runs are collected, sees every run
that was stored before it read the first page and still matches the filters exactly once, in order, and no run twice.
Runs collected during the walk appear on a new first page. (A run the collector stores late with a `created_at` older
than the client's position is not seen in that walk; it is seen on the next refresh.) The derived `activity_status`
and `duration_seconds` are computed when each page is read, so they can differ between pages for the same issue; they
are never a reason for a row to appear twice.

#### `GET /v1/activity` (daemon)

- Query parameters are read as optional text, never through axum's typed `Query` rejection (which answers plain text,
  not the contract's `Error`). Unknown parameters are ignored; a repeated parameter uses the first value.
- `agent`: a `factory.yaml` agent name (`Name` rules, at most 64 characters) → `400 invalid_query` when it is not a
  valid name. A valid name that is not an agent of the factory gives an empty page (`runs: []`, `next_cursor: null`):
  the runs of a removed agent are not reachable by its name.
- `issue`: `^[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$` (the contract's pattern) → else `400 invalid_query`. An unknown key gives
  an empty page.
- `status`: one of `waiting_on_you`, `running`, `failed`, `completed` → else `400 invalid_query`.
- `since`, `until`: RFC 3339 (`parse_rfc3339`) → else `400 invalid_query`; both given and `since >= until` →
  `400 invalid_query`.
- `limit`: decimal integer 1 to 200, default 50 → `0`, `201`, a sign, a non-digit or an overflow is
  `400 invalid_query`.
- `cursor`: the opaque value of an earlier `next_cursor`. Format, never documented to clients:
  `v1.<created_at millis>.<row id>`, matched against `^v1\.[0-9]{1,15}\.[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$`
  before any parse (at most 55 characters) → else `400 invalid_query`. A well-formed cursor that matches no row is
  valid (it is a position, not a reference), so a client never gets an error because a run was deleted. Encoding and
  parsing live in core (`ActivityCursor`).
- Response: `{"runs": [ActivityRun...], "next_cursor": "<cursor of the last row>" | null}`. `next_cursor` is `null`
  when the store returned `limit` rows or fewer.
- `400 invalid_query` uses one fixed message per parameter (`the agent filter is not valid`, ...) that never echoes
  the value.
- Setup mode: `409 setup_required`. State read failure: `500 internal`, `the state could not be read` (C2's fixed
  message).
- `now` (for in-flight durations) is the request's time, from the daemon's clock.

### 2. Stats

#### The document type moves to core

- `fogon-core` (`metrics::application`, next to `usage_report`) gains `StatsDocument` with `serde::Serialize` (the
  `serde` derive is already a dependency of `fogon-core`; `serde_json` stays a dev-dependency there) and a constructor
  `StatsDocument::new(period: (Timestamp, Timestamp), collection: Option<&CollectSummary>, report: &UsageReport)`. It
  holds exactly what `render_json` builds today: `schema`, `period {since, until}` (formatted by `format_rfc3339`,
  else the millis as text, as `show` does), `collection` (the six fields, `skipped: true` with zeros when there is no
  summary), `total`, `by_role`, `by_model`, `by_issue`, `by_stage`, `human_wait`, `unpriced_models`,
  `subscription_providers`, `incomplete_timelines`, with the same names, types and `null`s.
- **Key order.** Today `render_json` builds a `serde_json::Value`; without `preserve_order` its objects print their
  keys in sorted order. A derived `Serialize` prints fields in declaration order. So every struct of the document
  declares its fields in sorted order (and a group's label fields, such as `role` or `provider`, `model`, `billing`,
  sit in that order too), or serializes through a sorted map. Which one is the Developer's choice; the golden test
  (AC28b) decides.
- `fogon-cli/src/stats.rs` keeps the text renderer, the period parsing and the collection, and prints
  `serde_json::to_string(&StatsDocument::new(...))` where it printed `render_json(...)`. `render_json`, `group_json`,
  `labelled`, `time_json` and `stage_json` are removed from the CLI.

#### `GET /v1/stats` (daemon)

- `since`, `until`: RFC 3339 only (`parse_rfc3339`; no date-only form and no `7d`, unlike the CLI) → else
  `400 invalid_period`. Defaults: `until` = now, `since` = now minus 7 days (the contract's defaults). `since < 0`
  (before 1970) or `since >= until` → `400 invalid_period`. Fixed message, never the value. The same "read as text"
  rule as activity.
- Report: `usage_report(store, scope, since, until, &ReportRules)` with the factory's `CostRules` (built once at
  start from `factory.yaml`, as the CLI does) and `StageRules::from_template(template, now)` with the request's `now`
  (the template loaded once at start; the gates already come from it).
- `collection`: the `CollectSummary` of the daemon's last **successful** collector cycle (`skipped: false`), or the
  "skipped" object before the first one. A failed cycle does not replace it (`health.collector` reports failures).
- Response: the `StatsDocument`, serialized by axum's `Json`.
- Errors: setup mode `409 setup_required`; `MetricsError::Overflow` or a state read failure → `500 internal`,
  `the state could not be read` (C2's fixed message; the overflow cannot be fixed by the client either).
- Equality with the CLI: for the same state, the same `factory.yaml` and the same explicit period whose `until` is in
  the past, the body equals `fogon stats --no-collect --json --since <since> --until <until>`'s stdout in every field
  but `collection`. (With `until` in the past the open stage intervals end at `until`, not at `now`, so the two are
  deterministic; `stage_times` uses `min(until, now)`.)

### 3. Bounded board read (FOGO-90 N4)

What the board, the station states, C3's snapshot and diff need from history is bounded by a **window** of 24 hours
before the cycle's (or request's) `now`: the local day starts less than 24 hours before `now`, a station is
`handed_off` for 10 minutes, and a poll interval is at most 600 seconds.

`MetricsStore::board(scope, window_start)` (the existing method gains the parameter) loads:

- **Runs:** every run of the scope that is in flight, or whose `completed_at`, else `started_at`, else `created_at`
  is at or after `window_start`, or that is the latest run of its agent (largest `(created_at, id)` per
  `remote_agent_id`; the station rules look at an agent's latest run however old it is).
- **Issues:** every issue of the scope whose status is not `done` or `cancelled` (the brigade workflow's closed
  statuses, constants in core next to the run statuses), or that has a status change at or after `window_start`, or
  that has a run in the set above. Each issue carries only its runs from the set above.

`MetricsStore::board_timelines(scope, window_start)` (new) returns the timelines (every status change) of exactly the
issues `board` loads with the same rule. `service_board` and `service_snapshot` call these two with
`window_start = now - 24 h`; `timelines(scope)` stays as it is for `fogon stats` and `GET /v1/stats`.

What does not change: every C2 and C3 rule (rail, burners, pass, today, station states, kitchen state, the diff), and
every C2 and C3 test stays green unchanged. The one visible difference, written into the contract's `issue.added`:
an issue that left the window (closed, no change and no run for 24 hours) and is reopened later comes back as
`issue.added` with its current status, not as `issue.status_changed`, because the previous snapshot no longer holds
it. A client treats `issue.added` as an upsert by key, as it already must after a `resync`. (A final run that has no
`completed_at`, whose start is older than the window and that is not its agent's latest run gives no `run.finished`;
it changes no station state either. Accepted and named here.)

Cost after this change: each cycle reads the live issues, the runs of the last 24 hours, in-flight runs and one run
per agent, through the two new indexes; C3's snapshot holds the same set.

## Acceptance criteria

AC27 and AC28 of FOGO-85, made precise, plus the carried finding:

**Activity**

- AC27. `GET /v1/activity` against the emulator (`--poll-interval 5`, after the first cycle) lists the seeded runs
  newest first by `created_at` (then row id), each with the contract's `ActivityRun` fields: the `Run` fields, `issue`
  (`IssueRef` with title and project name), `description` (`developer on FOGO-1`, and `unmapped on <key>` for a run
  without a role), `activity_status` and `duration_seconds`. `agent`, `issue`, `status`, `since` and `until` filter
  as specified; an unknown agent name or issue key gives `{"runs": [], "next_cursor": null}`.
- AC27b. (Core) `activity_status` gives `running` for `queued`, `dispatched` and `running` runs; `waiting_on_you` for
  the latest final run of an issue in `ready_for_human` and in `blocked`, and not for an earlier final run of that
  issue (which is `completed` or `failed`); `completed` for `completed`; `failed` for `failed` and `cancelled`.
  `duration_seconds` is `completed - started` for a final run, `now - started` in flight, and `null` without
  `started_at`, for a final run without `completed_at`, and when negative. `description` uses `unmapped` without a
  role. `ActivityCursor` round-trips, and parsing refuses every malformed form listed under "GET /v1/activity".
- AC27c. (sqlite) With 7 runs over 3 issues and 2 agents (two with the same `created_at`), paging with `limit=2`
  returns every run exactly once, in order; inserting 2 newer runs and 1 run of the same `created_at` as the cursor
  but a larger row id between page reads adds no repeat and skips no run that was stored before the first page; each
  filter alone and combined returns exactly the matching runs; for each `status` value the rows returned are exactly
  those whose core `activity_status` (computed from the same rows) equals it; runs of an issue whose project is not
  in the query's projects are never returned; token sums per run equal the board read's (saturating, negatives as 0).
- AC27d. `limit=0`, `limit=201`, `limit=-1`, `limit=x`, `status=cooking`, `issue=fogo-1`, `agent=` with a name that
  breaks the `Name` rules, `since=2026-12-01` (no time), `since` after `until`, and the cursors `abc`, `v1.1.x`,
  `v2.1.<uuid>` and a 300-character value each give `400` with code `invalid_query` in the contract's `Error` shape,
  and no body echoes the value sent. A well-formed cursor that matches no row gives `200`. Setup mode gives
  `409 setup_required`.

**Stats**

- AC28. `GET /v1/stats?since=<a>&until=<b>` (an explicit period in the past) against the emulator's state after the
  first cycle equals, in every field but `collection`, the stdout of `fogon stats --no-collect --json --since <a>
  --until <b>` run on the same `HOME`, `factory.yaml` and state file, parsed as JSON. (The test runs the `fogon`
  binary of `fogon-cli` found next to `CARGO_BIN_EXE_fogond` in the target directory, which a workspace test run
  builds; when it is missing the test fails with a message naming `cargo build -p fogon-cli`. `fogon-daemon` gains
  no dependency on `fogon-cli`: an entry point never depends on another, architecture rule 3.) `collection.skipped` is `false`
  after the first successful cycle. Without parameters the body's `period` spans 7 days ending within a minute of the
  request. `since=7d`, `since=2026-12-01`, `since=x`, `since` equal to `until`, and a `since` before 1970 each give
  `400 invalid_period` in the `Error` shape. Setup mode gives `409 setup_required`.
- AC28b. (CLI golden) `fogon stats --json` prints the same bytes as before the move: a golden file of its stdout for
  the existing `tests/stats.rs` world (with collection, and with `--no-collect`, and with an empty state), recorded
  from `develop`'s code in the PR's first commit, before the move, is compared byte for byte after it. The text
  output's existing tests stay unchanged.

**Bounded board read (N4)**

- AC28c. (sqlite) With `window_start = T`, `board` and `board_timelines` return: a `todo` issue created a year before
  `T` with no runs (in); an issue moved to `done` 2 hours after `T` with its whole timeline (in); an issue `done`
  3 days before `T`, whose runs all ended before `T` and are not any agent's latest (out, with its runs and
  changes); a run created 3 days before `T` still in flight, with its issue (in); an agent's latest run 30 days
  before `T`, with its issue (in), while that agent's older runs are out.
- AC28d. Every existing C2 and C3 test passes unchanged, and a binary test shows that a cycle whose state holds 2,000
  closed issues older than 24 hours keeps them out of `/v1/service` and of the events, while `issue.added` is emitted
  for one of them when the emulator reopens it.

**Contract**

- AC28e. A contract test checks that the daemon's C4 routes and the contract's `x-fogon-part: C4` operations are the
  same (as C1 to C3 do), and every response body of the AC27 and AC28 tests validates against `ActivityRun` /
  `StatsDocument`.

## Data model

- Migration 6 `add_activity_indexes`: `idx_metric_runs_scope_created (scope, created_at, id)` and
  `idx_metric_runs_scope_issue_created (scope, remote_issue_id, created_at, id)`. No table or column changes.
- `MetricsStore`: `board` gains `window_start`; new `board_timelines` and `activity`. `scope_tokens` takes the set of
  runs it sums.
- In daemon memory: the last successful `CollectSummary` (six counters and its warnings; the warnings are not served).

## Error cases

| Case | Result |
| --- | --- |
| Setup mode | `409 setup_required` on both routes |
| A bad activity parameter or cursor | `400 invalid_query`, fixed message per parameter, value not echoed |
| A bad stats period | `400 invalid_period`, fixed message |
| Unknown agent name or issue key in activity | `200`, empty page |
| Well-formed cursor that matches no row | `200`, the runs older than its position |
| State read failure, token overflow in the report | `500 internal`, `the state could not be read` |
| No token, wrong `Host` or `Origin` | C1's envelope (`401` / `403`) |
| A closed issue outside the window is reopened | `issue.added` with its current status (contract text) |

## Inputs, trust boundaries and secrets (for the threat model)

- Inputs: the activity query (agent name, issue key, status, two timestamps, limit, cursor) and the stats period, all
  validated against fixed patterns or parsers before any use; the SQL is built with `sea-query` placeholders, never
  by string concatenation; the cursor is matched in full before its numbers are parsed, and its row id is only ever
  bound as a parameter.
- Data served: issue titles (escaped and cut by C2's `IssueTitle`, re-escaped on read), run ids, statuses, agent and
  project names, token counts, and the stats document `fogon stats --json` already prints. No new untrusted text.
  `x-fogon-untrusted` stays on the same fields.
- The cursor exposes a local row id (a UUID v7, which encodes the time the row was stored). It reveals nothing the
  same response does not already show, and only to the holder of the token.
- Cost per request: activity reads at most 201 runs and their usage rows through an index; stats reads the runs of
  the period (as `fogon stats` does; a request with a 50-year period costs what that CLI call costs, for a token
  holder only). The collector's per-cycle cost is bounded by live work (N4).
- No secret is read or served. C1's AC14 (no body contains the Multica or API token) covers both routes through the
  existing scan of every response body in the binary tests.

## Testing

- Unit (`fogon-core`): `activity_status`, `duration_seconds`, `description`, `ActivityCursor`, the activity use case
  with a fake store (agent name to ids, projects, `next_cursor`), `StatsDocument` with a fixture report (AC27b; AC28b
  is the CLI golden).
- Adapter (`fogon-sqlite`): activity paging, filters, status agreement, tokens (AC27c); the bounded board read
  (AC28c); migration 6 applies on a state at version 5 and the indexes exist.
- CLI (`fogon-cli/tests/stats.rs`): the golden bytes (AC28b).
- Binary (`fogon-daemon/tests/api.rs`, `fogond` against `fogon-multica-emulator`, `--poll-interval 5`): AC27, AC27d,
  AC28, AC28d, AC28e. Live criteria QA cannot run in its sandbox (no local port binding, D74) are `PASS (CI)` against
  these tests, as in C3.

## Contract

No version change: the contract stays `1.1.0`. The C4 operations are already in it, no daemon serves them yet, and C2
added `/v1/service` the same way. The changes are descriptions and one stricter documented format, none of which a
client could already depend on:

- `/v1/activity`: the order (`created_at` then a tie-breaker), `since` / `until` on `created_at`, the
  `activity_status` rule (latest run of the issue for `waiting_on_you`; `cancelled` is `failed`), the empty page for
  an unknown agent or issue, `400 invalid_query` for any bad parameter, and the paging guarantee. `ActivityRun`'s
  field descriptions say the same.
- `/v1/stats`: `since` / `until` are RFC 3339 only, `400 invalid_period`; `collection` is the last successful cycle.
- `issue.added`: may also mean an issue that came back into the bounded read (upsert by key).

## Demo plan (PR description)

With the C1 demo's daemon running against the emulator seed:
`curl -s "$URL/v1/activity?limit=2" -H "Authorization: Bearer $TOKEN"`, then the same with `&cursor=<next_cursor>`;
`curl -s "$URL/v1/activity?status=waiting_on_you" ...`; `curl -i "$URL/v1/activity?limit=0" ...` → `400`;
`curl -s "$URL/v1/stats?since=...&until=..." ...` next to `fogon stats --no-collect --json --since ... --until ...`.

## New production dependencies

None. `fogon-core` already depends on `serde` with `derive`; `serde_json` stays a dev-dependency of `fogon-core` and
is already a dependency of `fogon-cli` and `fogon-daemon`.

## Size estimate

About 640 lines of production code:

| Part | Lines |
| --- | --- |
| Core: `ActivityRun`, `activity_status`, duration, description, `ActivityQuery`, `ActivityCursor`, the activity use case | 130 |
| `fogon-sqlite`: keyset activity read with filters and the status form, generalized `scope_tokens` | 120 |
| `fogon-sqlite`: migration 6 (two indexes) | 25 |
| Daemon: `GET /v1/activity` (text parameters, `400`s, JSON) | 90 |
| Core: `StatsDocument` moved from the CLI with sorted fields (the CLI loses about the same) | 110 |
| Daemon: `GET /v1/stats` (period, engine keeps `CostRules`, template and the last summary) | 70 |
| N4 (carried from FOGO-90's design review): bounded `board` and new `board_timelines` in `fogon-sqlite` 70, window in `service_board` / `service_snapshot` and closed-status constants in core 25 | 95 |

Up from FOGO-85's 330: the activity status rule needs the "latest run of its issue" join and the cursor and query
validation were not counted (about 90), the stats move must keep the key order (about 20), and N4 (95) is carried
into this part as FOGO-90's design and security reviews asked (P5). Under the 800 guideline, so one PR; it touches
the same read model and store, and splitting N4 out would leave the review's note unplaced again. No other finding is
carried: FOGO-90's P1 to P4 name other parts or are fixed.
