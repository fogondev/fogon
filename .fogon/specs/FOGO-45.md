# FOGO-45: brigade metrics D, emulator support for `fogon stats`

Part D of FOGO-41. The behavior of `fogon stats` (stage times, gate rejections, human wait) is specified in
`.fogon/specs/FOGO-41.md` (branch `fogon/FOGO-41`, "Stages, rejections and human wait", AC 23–31) and is already
implemented in PR #26. This spec covers only what the human added when the PR reached The Pass: the emulator must serve
the whole Multica contract (D48), so it grows to serve the three read-only operations `fogon stats` calls.

Contracts:

- `.fogon/contracts/multica.yaml` **1.2.1** (commit `a51b543`, by the human): `listIssues`, `listIssueRuns`,
  `getIssueTimeline`, both list responses bare arrays, truncation in the `X-Timeline-Truncated` header.
- `.fogon/contracts/multica-emulator.yaml` **1.1.0** (this spec): the seed gains `issues`, `task_runs` and `timelines`.

## Problem

With contract 1.2.1 on the branch, `every_operation_of_the_contract_is_routed` in `crates/fogon-multica-emulator`
fails: the emulator has no route for `listIssues`, `listIssueRuns` and `getIssueTimeline`. The human decided not to
relax that test. Without those routes the PR's `## Demo` of `fogon stats` cannot run against the emulator either
(FOGO-31 decision 6 and 7: demos run only through the committed `examples/demo.sh`).

## Scope

- Seed: `issues`, `task_runs`, `timelines` (schemas `SeedIssue`, `SeedTaskRun`, `SeedTimeline` in
  `multica-emulator.yaml` 1.1.0), validated like the rest of the seed, kept in the state and returned by
  `GET /_emulator/state`, and re-validated by `Emulator::with_state`.
- Routes for the three operations, with the behavior below.
- `every_operation_of_the_contract_is_routed` counts 24 operations.
- The example seed `examples/handmade-brigade.json` and `examples/demo.sh` grow so the demo shows `fogon stats` in text
  and `--json`.
- `README.md` of the crate and its `--help` pointer stay correct (seed keys listed).

## Non-goals

- No write endpoint for issues, runs or timelines (the real adapter never writes them; tests change them through
  `Emulator::with_state`).
- No server-side cut of timelines at 2 000 entries: the seed holds the already-cut result and sets `truncated`.
- No change to `fogon stats` itself, to `multica.yaml`, or to FOGO-41's acceptance criteria.
- No legacy paginated timeline (`limit`, `before`, `after`, `around`): the contract forbids the adapter to send them.

## Behavior

All three need the bearer token and `X-Workspace-Slug` like every other `/api/` endpoint (401 / 400 / 403 as in
FOGO-31). Responses are `200` with `Content-Type: application/json`.

### `listIssues` — `GET /api/issues?workspace_id=…&project_id=…&limit=100&offset=…`

This is the first route that takes a query string; every other route keeps FOGO-31's rule (any query → 501).

- The query must have exactly the four parameters `workspace_id`, `project_id`, `limit`, `offset`, each once, in any
  order: `workspace_id` and `project_id` lowercase UUIDs, `limit` exactly `100`, `offset` a non-negative decimal
  integer without sign or leading zeros (other than `0`) and at most 10 digits. Anything else (missing, repeated or
  extra parameter, a bad value, percent-encoded characters where a plain value is expected) is **invalid for the
  contract**: `400` and a line in `unexpected`.
- `workspace_id` other than the seed's `workspace.id` → `403` `{"error":"not a member of this workspace"}` (business
  error, not in `unexpected`).
- A `project_id` that matches no seeded project, or matches one with no issues → `{"issues": [], "has_more": false,
  "total": 0, "limit": 100, "offset": <offset>}` (the real server filters; it does not answer 404).
- Otherwise: the seeded issues with that `project_id`, in seed order, sliced `[offset, offset + 100)`;
  `has_more` is `offset + 100 < total`; `total` the number of issues of the project. Each issue is returned as seeded
  (all fields).

### `listIssueRuns` — `GET /api/issues/{id}/task-runs`

- Unknown issue ID → `404`. Any query string → `501` (FOGO-31).
- Otherwise the bare array `task_runs[<id>]` as seeded, or `[]` when the key is absent.

### `getIssueTimeline` — `GET /api/issues/{id}/timeline`

- Unknown issue ID → `404`. Any query string (including `limit`, `before`, `after`, `around`) → `501`.
- Otherwise the bare array `timelines[<id>].entries` as seeded, or `[]` when the key is absent.
- When `timelines[<id>].truncated` is not empty, the response carries `X-Timeline-Truncated: <truncated>`;
  otherwise the header is absent.

### Seed validation (added to FOGO-31 "Seed"; all problems reported, JSON path named, token never printed)

- `issues[]`: `SeedIssue`. `id` a UUID unique across the seed; `identifier` matches `^[A-Z][A-Z0-9]*-[0-9]+$`, at most
  128 characters, unique among issues; `project_id` null or a seeded project; `status` a key of `statuses`;
  `updated_at` (and `last_activity_at` when present and not null) match the `DateTime` pattern.
- `task_runs`: keys are seeded issue IDs; each run is a `SeedTaskRun`: `id` a UUID unique across the seed; `issue_id`
  equal to its key; `agent_id` null, absent or a UUID (any; not a reference); `status` non-empty; date-times match
  `DateTime` or are null; `usage` null, absent or an array of objects with non-empty `provider` and `model` and the
  four token counts as non-negative JSON integers (no fraction, no exponent, at most `u64::MAX`).
- `timelines`: keys are seeded issue IDs; each value is a `SeedTimeline` (`entries` required, only `entries` and
  `truncated`); every entry has a UUID `id` unique across the seed, `type` `activity` or `comment`, `created_at`
  matching `DateTime`, an `action` string when `type` is `activity`, and an object `details` with non-empty string
  `from` and `to` when `action` is `status_changed`. `truncated` one of `""`, `activity`, `comment`,
  `activity,comment`.
- New IDs generated by writes keep skipping every ID present, including the new entities' IDs.

### Example seed and demo

- `examples/handmade-brigade.json` gains, for project `fogon`, enough data that every part of the report shows a
  value: at least three issues; runs with `usage` from at least three brigade agents and two models, one run still in
  flight (`running`) and one whose `agent_id` is not a seeded agent; timelines that go through the brigade statuses,
  include one gate rejection (a step to its `back_status_key`), one stay in `ready_for_human`, one issue whose
  timeline has `truncated: "activity"`, and comments mixed in (which must be ignored). All timestamps inside a fixed
  period of January 2026, no fraction of a second required.
- `examples/demo.sh` appends, after the existing sequence, `fogon stats --since 2026-01-01 --until 2026-02-01` and the
  same with `--json`, with the same environment rules as the rest of the script (FOGO-31 decision 7). A fixed period
  makes the output reproducible; the default `7d` would not be.
- The PR's `## Demo` is the unedited output of `examples/demo.sh`. The FOGO-41 demo "against the brigade's own
  Multica, tokens only" is replaced by this emulator demo, per the human's routing in this issue.

## Acceptance criteria

Emulator tests go through its library or binary (`crates/fogon-multica-emulator/tests/`); the end-to-end one through
the real `fogon` binary.

E1. `every_operation_of_the_contract_is_routed` passes against `multica.yaml` 1.2.1 and asserts 24 operations; the
    test itself is not relaxed otherwise.
E2. A seed with 150 issues of one project and 3 of another: `listIssues` for the first with `offset=0` returns 100
    issues (seed order) and `has_more: true`, with `offset=100` 50 and `has_more: false`; for an unknown project
    `{"issues": [], "has_more": false, ...}`; `unexpected` stays empty.
E3. `listIssues` with a missing parameter, an extra parameter, `limit=50`, `offset=-1` or a non-UUID `project_id`
    answers `400` and adds one line to `unexpected`; with another `workspace_id` answers `403` and adds none.
E4. `listIssueRuns` returns the seeded runs with every field as seeded (including unknown fields and `usage: null`),
    `[]` for a seeded issue without runs, and `404` for an unknown issue.
E5. `getIssueTimeline` returns the seeded entries in seed order; for an issue with `truncated: "activity"` the response
    has the header `X-Timeline-Truncated: activity`, for one with `""` or no key it has no such header; an unknown
    issue answers `404`; `?limit=10` answers `501` and is listed in `unexpected`.
E6. The real adapter reads the emulator's answers without a single `skipped` warning: `fogon stats` (E9) against the
    example seed prints no skipped-entry line on stderr. (The adapter keeps its own simulated-server tests; no
    adapter crate gains a dependency on the emulator, so the architecture rules are untouched.)
E7. An invalid seed reports, each on its own line with its JSON path: an issue `status` not in `statuses`, a
    duplicate `identifier`, an issue with an unknown `project_id`, a `task_runs` key that is not a seeded issue, a run
    whose `issue_id` differs from its key, a negative or fractional token count, a timeline entry with a non-UUID
    `id`, a `status_changed` activity without `details.to`, a `truncated` value outside the enum, an ID reused between
    an issue and a run. Exit code 2, nothing on stdout, the token in no line.
E8. A 1.0.0 seed without the new keys still loads and behaves as before; `GET /_emulator/state` returns `issues: []`,
    `task_runs: {}`, `timelines: {}`, and a state with the new keys round-trips (state → seed → same state).
E9. `crates/fogon-cli/tests/e2e.rs` (or a new e2e test) runs `fogon stats --since 2026-01-01 --until 2026-02-01
    --json` against the emulator started from the example seed and asserts: `by_stage` non-empty, at least one gate
    with a rejection, `human_wait` present, `incomplete_timelines` names the truncated issue, and the log's
    `unexpected` is empty.
E10. `examples/demo.sh` runs to the end with exit code 0 and prints both `fogon stats` outputs; the PR's `## Demo`
    contains that output unedited.
E11. `make check` is green.

## Error cases

| Case | Answer |
| --- | --- |
| `listIssues` with a malformed or incomplete query | `400`, listed in `unexpected` |
| `listIssues` with another workspace's `workspace_id` | `403` |
| Unknown issue on `listIssueRuns` / `getIssueTimeline` | `404` |
| Any query on `listIssueRuns` / `getIssueTimeline` | `501`, listed in `unexpected` |
| Invalid seed | Exit 2, one stderr line per problem (FOGO-31) |

## Security

- **Inputs**: the seed (trusted author, validated) and the query string of `listIssues`, the first query the emulator
  parses. It comes from the client: parse it without decoding into anything but the four expected values, bound
  `offset` (at most 10 digits) so slicing cannot overflow, and escape it in logs and `unexpected` like the path
  already is (`\xNN`). The header value `X-Timeline-Truncated` comes only from the seed and is limited to the enum, so
  no header injection is possible.
- **Trust boundaries**: unchanged. The emulator binds `127.0.0.1` only; the demo keeps FOGO-31 decision 7 (only
  `FOGON_EMULATOR_*` variables, `env -i`, temporary state), so `fogon stats` in the demo can never reach the real
  Multica.
- **Secrets**: none new. The example seed keeps the placeholder token; run fixtures hold no real `result`,
  `attribution` or e-mail (the adapter does not read them, and the seed must not invent personal data either).
- **Resources**: responses are built from the seed only; the 8 MiB body cap of the adapter is not exercised by the
  example seed (no test needs a multi-megabyte seed).

## Data model

No state change in `fogon`. The emulator's in-memory state (JSON) gains three keys, mirroring the seed.

## Dependencies

None new. The query parser uses the standard library; the emulator keeps its current dependencies.

## Testing

- Unit / library tests in `crates/fogon-multica-emulator` for E1–E5, E7, E8.
- End to end through the `fogon` binary for E6 and E9; `demo.sh` for E10.

## Size

About 250 lines of production code (routes and query parsing about 100, seed validation about 120, wiring and README
about 30), plus the example seed and tests. PR #26 already carries about 650, so the PR ends near 900.

Size exception: the human asked for this to land in PR #26 before it is marked ready, because the contract 1.2.1 on
the branch makes the emulator test fail; a separate PR would leave `fogon/FOGO-45` red. The emulator change is a
separate commit series in the same PR, so it can be reviewed on its own.
