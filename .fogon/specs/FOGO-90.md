# FOGO-90: fogond C3 — ordered, resumable event stream and kitchen state

Part C3 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("Event stream (the core)", "Collector", "Kitchen
state"), the contract `.fogon/contracts/fogond.yaml` (operations with `x-fogon-part: C3`, schemas `Event`, `EventId`,
`KitchenState`, `Run`, `Tokens`, `IssueRef`) and ADR 0015 (accepted, D58). This file does not repeat them. It
records how C3 fits what C1 (FOGO-88) and C2 (FOGO-89) actually built on `develop`, and the decisions the parent spec
left open. Where this file and FOGO-85 differ, this file is the newer one, and FOGO-85 is updated in the same PR.

## Problem

The desktop app and its mascot must follow the kitchen live and resume after a disconnect without losing or
duplicating events. C2 collects into the state and answers `GET /v1/service` on request, but nothing tells a client
that something changed.

## Scope

- `fogon-core`: the run fields the events need (`BoardRun` gains `id`, `role`, `tokens`), the kitchen state, the
  snapshot of one cycle, and the diff of two snapshots into event payloads. Pure functions, tested with fixtures.
- `fogon-sqlite`: the board read (`StateStore::board`) also returns each run's remote id, role and summed tokens.
- `fogon-daemon`: the event log (ids, ring buffer, broadcast), `GET /v1/events` (SSE), `GET /v1/kitchen/state`, and
  the collector appending the diff and `collector.failed` / `collector.recovered`.

## Non-goals

- `pr.shipped`. It needs the issue's linked PRs, and neither `fogon-multica` nor the emulator can read them yet
  (FOGO-85 "Orchestrator and GitHub operations": "List an issue's linked PRs" is missing). It moves to C7, which adds
  that read (new AC38b in FOGO-85), and to W4 for the merge action, which already lists it. The event type stays in
  the contract.
- Every other event type (`station.action`, `pass.changed`, writes, chat, approvals): their parts emit them through
  the same log.
- No change to the security envelope (C1) or to the board rules (C2). No contract version change (see "Contract").

## What C1 and C2 built that C3 builds on (checked on `develop`, 2026-12-08)

| Built | Where | What C3 does with it |
| --- | --- | --- |
| Request checks, error model, `CONTRACT_VERSION` 1.0.0 | `fogon-daemon/src/app.rs` | Both routes sit behind the same `envelope`; `Last-Event-ID` is already in the CORS allow-headers |
| `App { engine: Option<Arc<Engine>> }`, setup mode is `engine: None` | `app.rs`, `main.rs` | The event log lives in `App`, not in `Engine`, so `/v1/events` answers in setup mode (FOGO-85 "Process and options") |
| Collector: `Engine::cycle` runs `collect_usage`, keeps `last_success_at` / `last_error` (escaped with `quote`) | `fogon-daemon/src/engine.rs` | After a successful collect, the cycle builds the board and diffs it; the failure streak drives `collector.failed` / `recovered` |
| `service_board` / `build_board` with `project: None`, `station_state`, `Board { burners, pass, today }` | `fogon-core/src/metrics/` | The kitchen state and the snapshot are built from the unfiltered board, so station rules are not repeated |
| `BoardRun { agent, status, created_at, started_at, completed_at }`, no run id | `fogon-core/.../board.rs`, `fogon-sqlite/src/metrics.rs` (`board`) | Gains `id`, `role`, `tokens`: the diff needs run identity and the contract's `Run` needs all three |
| `RunStatus::in_flight()` (final = `completed`, `failed`, `cancelled`) | `fogon-core/.../metrics/domain/mod.rs` | `Run.in_flight`, and "appears final" in the diff |
| Contract test per part (`the_routes_of_part_c2_are_the_contracts`) | `fogon-daemon/tests/api.rs` | C3 adds the same test for `C3` |
| `axum` 0.8.9 with `tokio` feature (`axum::response::sse` and `KeepAlive` are available) | workspace `Cargo.toml` | No new axum feature |

## Behavior

### Run fields (core and sqlite)

`BoardRun` gains:

- `id`: the run's remote id (`metric_runs.remote_id`).
- `role`: `metric_runs.role` as `Role`, or none.
- `tokens`: the sums of `metric_usage` input, output, cache read and cache write over the run's rows; `total` is
  their sum, or `null` when the run has no usage row yet (the contract's `Tokens`). C4's activity endpoint reuses
  this. One grouped read for all runs, never a query per run. The sums saturate and never go below 0 (CISO N3):
  SQLite's `SUM` raises on integer overflow, which would fail every cycle, so a stored value below 0 counts as 0
  and the addition saturates at `i64::MAX` (summed in Rust over the rows, or with `TOTAL` and a clamp; either way
  the adapter test below decides).

Fixtures and the stats paths that build `BoardRun` add the fields; no rule of C2 changes.

### Snapshot, kitchen state and diff (core)

- `KitchenState` (core): from a `Board` built with `project: None`:
  `agents_active` = burners in `cooking`; `waiting_at_pass` = `pass` not empty; `task_blocked` = `today.burned > 0`
  (issues in `blocked` now); `stations` = `[{agent, state}]` from `burners`, in factory order.
- `Snapshot` (core), one per successful cycle: every issue of a factory project by key (its `IssueRef`), every run of
  those issues by run id (issue key, the run as the contract's `Run`), the station state per agent, and the
  `KitchenState`. Issues of a project not in the factory are left out, as the board does.
- `diff(previous, next) -> Vec<EventPayload>`, in this order, each group sorted as given:
  1. `issue.added` for a key not in `previous` (by key);
  2. `issue.status_changed` `{issue, from, to}` for a key whose status differs (by key);
  3. `run.started` for a run id not in `previous` that is in flight; `run.finished` for a run that is final now and
     was in flight in `previous` or is not in `previous` (so a run first seen final gives only `run.finished`); by
     `created_at`, then id;
  4. `station.changed` `{agent, from, to}` per agent whose state differs (factory order);
  5. `kitchen.changed` with the whole `KitchenState` when it differs.
  Equal snapshots give nothing. A station that leaves `handed_off` because ten minutes passed changes at the next
  cycle, since the board is built with that cycle's `now`.

### Event log (daemon)

- Created at start in every mode. `epoch`: 8 lowercase hex characters from `getrandom` (already a dependency).
  `seq` starts at 1.
- One `Mutex` holds `next_seq`, a `VecDeque` of the last 1,024 events and a `tokio::sync::broadcast::Sender` with
  capacity 256. `append(type, data)` assigns the id, serializes `data` once to one line of JSON (shared, `Arc<str>`),
  pushes it to the ring (dropping the oldest past 1,024) and sends it, all under the lock. Producers in C3: the
  collector. Later parts call the same `append` after their write succeeds.
- `subscribe(resume)` takes the lock once, copies the events to replay and creates the receiver under it, so no event
  is both replayed and received live, and none falls between the two.

### `GET /v1/events`

- Resume point: the `Last-Event-ID` header, else the `last_event_id` query parameter; the header wins when both are
  given.
- No resume point: the first event is `hello` `{epoch, last_event_id, started_at, contract_version}`, where
  `last_event_id` is the newest event's id or `null` when the log is empty.
- Resume `<epoch>-<n>` is valid when the epoch is this daemon's and `first - 1 <= n <= last` (`first`, `last`: the
  oldest and newest `seq` in the ring; with an empty ring only `n = 0` is valid). Then every event with `seq > n` is
  sent in order, then live events. Anything else gives `resync` first, then live events: another epoch, `n` older
  than the ring, `n` newer than the last event, or a value that does not match `EventId` (no error status: a client
  that sent a bad id refetches the read models like after a restart).
- `hello` and `resync` are per-stream and do not enter the log. Their `id:` is the newest event's id, or
  `<epoch>-0` when the log is empty, so a client that stores the last id it saw can always resume from it.
- Slow client: when the receiver reports `Lagged`, the stream sends `resync` and continues with the next event it
  receives. Memory per client is the receiver's cursor; the backlog is the shared 256-slot channel and the 1,024-slot
  ring, whatever the clients do.
- Keep-alive: axum's `KeepAlive` with a 15-second interval and the text `keep-alive` (`: keep-alive`).
- Each frame: `id: <epoch>-<seq>`, `event: <type>`, `data: <one line of JSON>`. The response is `text/event-stream`
  and carries the envelope's headers (`Cache-Control: no-store`, `nosniff`, CORS for allowed origins).
- Open streams are capped at 32 (CISO N2). A guard counts each stream while its response body lives and is dropped
  when the stream ends or the client goes away. The 33rd concurrent request gets `503 too_many_streams` with a fixed
  message, before any replay.
- Shutdown (CISO F1). An SSE response never finishes on its own, and axum's `with_graceful_shutdown` waits for open
  connections, so C1's shutdown alone would hang while one client is connected. C3 changes it:
  1. `main` creates a `tokio::sync::watch` stop channel and keeps the sender. The `App` holds a receiver.
  2. The stop future that `with_graceful_shutdown` awaits first waits for `SIGINT` / `SIGTERM` (C1's `stop_signal`),
     then sends `true` on the channel, then returns.
  3. Every stream selects on the receiver alongside its event receiver and keep-alive. When it sees the stop, it
     ends the response body (no more frames; the client reads end of stream). A stream opened after the stop ends
     at once.
  4. A backstop: if `axum::serve` has not returned 5 seconds after the stop was sent, `main` stops waiting, aborts
     the collector, removes the connection file and exits 0 anyway.
  The connection file is removed on both paths (the token in it is then worthless anyway). The collector stops as in
  C1.

### Collector events

`Engine::cycle` after C3:

1. `collect_usage` as in C2. On failure: keep the last snapshot, set `last_error` as today, and append
   `collector.failed` `{message}` with the same `quote`d line only for the first failure of a streak.
2. On success, build the board with `project: None` and the cycle's `now`, then the snapshot. A board read that
   fails counts as a failed cycle (step 1).
3. If the cycle ends a failure streak, append `collector.recovered` first.
4. If there is no previous snapshot, store this one and append nothing (the baseline). Otherwise append every payload
   of `diff(previous, next)` in order, then store `next`.

### `GET /v1/kitchen/state`

- Answers the contract's `KitchenState`, built on request from the stored state (the same `service_board` with
  `project: None`), as `GET /v1/service` is. A `kitchen.changed` event carries the whole state, so a client that
  read a newer state and then receives an older-cycle event ends equal at the next cycle.
- Setup mode: `409 setup_required`, like `/v1/kitchen`. State read failure: `500 internal` with the fixed message of
  C2 (`the state could not be read`, FOGO-89 S3).

## Acceptance criteria

AC21 to AC26 of FOGO-85, with the `pr.shipped` clause of AC26 moved to C7 (AC38b). Precisely, for this part:

- AC21. (Core) `diff` emits `issue.added`, `issue.status_changed` (`from`, `to`), `run.started`, `run.finished` (only
  `run.finished` for a run first seen final; `run.started` then `run.finished` across two snapshots for one that goes
  from in flight to final), `station.changed` and `kitchen.changed`, in the order of "Snapshot, kitchen state and
  diff"; equal snapshots emit none. One fixture per event type, plus one for the order.
- AC21b. (Core) The kitchen state: `agents_active` counts `cooking` stations, `waiting_at_pass` and `task_blocked`
  follow `ready_for_human` and `blocked` issues, and `stations` lists every factory agent in file order.
- AC21c. (sqlite) The board read returns each run's remote id, role and token sums; a run without usage rows has
  zero counts and `total: null`. With a usage row of `i64::MAX` plus another positive row, the sum is `i64::MAX`
  and the cycle succeeds; a negative stored value counts as 0 (CISO N3).
- AC22. A stream without a resume point starts with `hello` (`epoch`, `last_event_id`, `started_at`,
  `contract_version`). After the emulator changes a status and starts and completes a run, the stream carries
  `issue.status_changed`, `run.started`, `run.finished` and `station.changed` with strictly increasing `seq`, within
  two poll intervals (`--poll-interval 5`).
- AC23. Reconnecting with `Last-Event-ID: <epoch>-<n>` replays exactly the events after `n`, in order, then live
  ones; with another epoch, an `n` older than the ring, an `n` newer than the last event, or a malformed value, the
  first event is `resync`; `?last_event_id=` behaves the same, and the header wins over the query.
- AC24. A receiver that is not read while more than 256 events are appended gets `resync` and then the newer events;
  the log never holds more than 1,024 events. Checked with an in-process test of the event log and the stream's frame
  sequence in `fogon-daemon` (a black-box test cannot control the kernel's socket buffers, which absorb the backlog
  first).
- AC25. A `: keep-alive` comment arrives within 16 seconds on an idle stream; the first successful cycle emits no
  events; with the emulator down, `collector.failed` is emitted once per failure streak (its `message` equals
  `health.collector.last_error`), and `collector.recovered` once when it answers again. No frame of that stream,
  `collector.failed` included, contains the Multica token (the test keychain's) or the API token (C1's AC14
  extended to the stream, CISO N1).
- AC25b. (Shutdown, CISO F1) With one stream open and idle (and a second one open in setup mode, in a separate test),
  `SIGTERM` makes `fogond` exit 0 within 5 seconds, the connection file is gone, and the client's read of the stream
  ends (end of stream, not a hang until the test's timeout).
- AC25c. (Cap, CISO N2) With 32 streams open, a 33rd `GET /v1/events` gets `503 too_many_streams` in the contract's
  `Error` shape; after one stream closes, a new one is accepted.
- AC26. `GET /v1/kitchen/state` returns `agents_active`, `waiting_at_pass`, `task_blocked` and per-station states
  matching the emulator's seeded timeline; `kitchen.changed` is emitted when any of them changes; setup mode answers
  `409 setup_required` on `kitchen/state` and still streams `hello` on `events`.
- AC26b. A contract test checks that the daemon's C3 routes and the contract's `x-fogon-part: C3` operations are the
  same (as C1 and C2 do), and every event frame's `data` validates against the contract's `Event` payload for its
  type.

## Data model

No new table and no migration. `BoardRun` gains three fields read from the existing `metric_runs` and `metric_usage`.
The event log, ring and snapshot are in memory only; a restart changes the epoch and clients resync (ADR 0015).

## Error cases

| Case | Result |
| --- | --- |
| Setup mode | `events`: `hello`, keep-alives, no collector events. `kitchen/state`: `409 setup_required` |
| Bad, foreign or stale resume id | `200`, stream starts with `resync` |
| Client lags past 256 | `resync`, then newer events |
| Orchestrator down | `collector.failed` once per streak; last snapshot kept; no diff events |
| State read fails during a cycle | Counts as a failed cycle |
| State read fails on `kitchen/state` | `500 internal`, fixed message |
| No token, wrong `Host` or `Origin` | C1's envelope (`401` / `403`) before the stream opens |
| 32 streams already open | `503 too_many_streams`, fixed message |
| `SIGINT` / `SIGTERM` with streams open | Every stream ends, the server drains, exit 0; at most 5 s after the signal in any case; connection file removed |
| A usage value overflows or is negative | Sums saturate, negatives count as 0; the cycle succeeds |

## Inputs, trust boundaries and secrets (for the threat model)

- Inputs: the resume id (header or query, matched against `^[0-9a-f]{8}-[0-9]{1,19}$` before any parse; a `seq` that
  overflows `u64` is treated as malformed), and the orchestrator's data already in the state (titles escaped and cut
  by C2, statuses, run ids, agent ids).
- Every event payload is built from the same `IssueRef`, `Run` and station data the read models already serve: no new
  untrusted text. `collector.failed.message` is the `quote`d one-line error that `health` already serves (FOGO-89
  security review: no token, no title).
- The stream needs the bearer token like every route. Memory is bounded per daemon (1,024 events in the ring, 256 in
  the channel) and per client (a cursor); each open stream costs one task and one connection on loopback, for a
  holder of the token only, and at most 32 are open at once (AC25c).
- Availability of the stop: open streams never keep the daemon (and its token file) alive after `SIGINT` / `SIGTERM`
  (AC25b).
- No secret enters an event. AC14 of C1 (no response body or event contains the Multica or API token) applies to the
  stream and is extended to it in AC25's emulator test.

## Notes for later parts

- C4 (CISO N4): every cycle reads all issues and runs of the scope (C2's board read), and C3's snapshot keeps them
  all, so cost grows with history. C3 keeps C2's read as is; C4's paging query is the place to bound it (for example,
  the snapshot and the board read only open issues plus runs of the last day). Recorded in FOGO-85's C4 row.

## Testing

- Unit (`fogon-core`): the diff, the kitchen state and the snapshot with fixtures (AC21, AC21b), through the public
  `metrics` interface.
- Adapter (`fogon-sqlite`): the board read with runs, roles and usage rows, including the overflow and negative
  rows (AC21c).
- In-process (`fogon-daemon` module tests): the event log's ids, ring bound, replay window and lag (AC23 window
  edges, AC24).
- Binary (`fogon-daemon/tests/api.rs`, `fogond` against `fogon-multica-emulator`, `--poll-interval 5`): AC22, AC23,
  AC25 (with the token scan of every frame), AC25b (`SIGTERM` with open streams, as C1's AC6 test sends it), AC25c,
  AC26, AC26b.

## Contract

`info.version` goes from `1.0.0` to `1.1.0`, with the daemon's `CONTRACT_VERSION` in the same PR (C1's contract test
compares them). This is a minor change: `GET /v1/events` gains a `503` response, and the error list gains
`503 too_many_streams` (CISO N2). Adding an error code is minor (FOGO-85 "Versioning"), and no client exists yet. The
description of `/v1/events` also gains these clarifications: the `id` of `hello` and `resync`, the header winning over
the query, a malformed id giving `resync`, and the cap. No operation or schema changes otherwise. The contract's header
comment now says CH1 bumps to `1.2.0` (it said `1.1.0`).

## New production dependencies

None beyond ADR 0015: `tokio-stream` 0.1.19 with `sync` (approved there for exactly this; it may be replaced by a
hand-written `Stream` over the receiver, in which case it is not added). `tokio`'s `sync` and `time` features are
already on in `fogon-daemon`.

## Size estimate

About 490 lines of production code: core run fields, snapshot, kitchen state and diff 150; `fogon-sqlite` board read
with id, role and saturating token sums 35 (N3); event log, ring and ids 90; SSE endpoint with resume and lag 110;
stop channel, stream end on stop and the 5-second backstop in `main` 25 (F1); stream cap and `503` 20 (N2); collector
events and failure streak 40; kitchen state endpoint 20. Up from FOGO-85's 400 because `BoardRun` lacks the run
identity the diff needs (found against C2's code) and because of this part's own design review (F1, N2, N3: about
50 lines). `pr.shipped` (about 30 lines) moves to C7. No earlier findings are carried into C3: FOGO-85's design
findings name other parts, and FOGO-89's non-blocking S1 to S4 are fixed or name other owners. Under the 800
guideline.

## Design review pass 1: how each finding is addressed

| Finding | Where in this spec |
| --- | --- |
| F1 (blocking): an open stream blocks shutdown | "GET /v1/events", Shutdown: a `watch` stop channel that every stream observes, sent before graceful shutdown waits, plus a 5-second backstop; AC25b |
| N1: AC14 extended to the stream, not in an AC | AC25 now scans every frame for both tokens |
| N2: open streams unbounded | Cap of 32, `503 too_many_streams`; AC25c; contract `1.1.0` |
| N3: `SUM` overflow and negative values | Saturating sums, negatives as 0, one grouped read; AC21c |
| N4: read cost grows with history | Not in C3; "Notes for later parts" and FOGO-85's C4 row |
