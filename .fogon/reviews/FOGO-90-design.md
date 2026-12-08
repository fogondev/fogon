# FOGO-90 design review (CISO)

## Pass 1: head `c4eda9b` (`fogon/FOGO-90`): **rejected**

Reviewed `git diff origin/develop...c4eda9b`: `.fogon/specs/FOGO-90.md` (new), `.fogon/specs/FOGO-85.md` (AC26, AC38b,
the C3 and C7 rows), `.fogon/contracts/fogond.yaml` (`/v1/events` description only). I read them against the
merged C1 and C2 code on `develop`: `fogon-daemon/src/app.rs` (`envelope`, `check`), `fogon-daemon/src/main.rs`
(`serve`), `fogon-sqlite/src/metrics.rs` (`board`) and the contract schemas `Event`, `EventId`, `Run`, `Tokens`,
`IssueRef` and `KitchenState`.

### Earlier findings carried into C3

- FOGO-85 design pass 1, "Daemon memory" row: it said "256-event queue per client". The C3 spec uses one shared
  256-slot broadcast channel plus the 1,024-event ring, so memory does not grow with the number of clients. That is
  the same bound or a tighter one: ok.
- No other FOGO-85 design note names C3. FOGO-89's S1 to S4 are fixed or belong to other owners, as the Architect
  says.
- `pr.shipped` moved to C7. AC38b is in FOGO-85 and the Architect updated FOGO-94. Its de-duplication ("never twice
  for the same issue in one daemon run") will be checked at C7's gates.

### Threat model

| Asset / input | Threat | Control in the spec | Verdict |
| --- | --- | --- | --- |
| Event stream | Read without the token, from a browser page, or by DNS rebinding | The route sits behind C1's `envelope`: exact `Host`, `Origin` allow-list, bearer token checked before `next.run` for `GET` (checked in `app.rs`). The token never goes in the query; only the resume id does | ok |
| Resume id (header or query) | Parser abuse, overflow, replay of another epoch | Matched against `^[0-9a-f]{8}-[0-9]{1,19}$` before parsing (19 digits always fit in `u64`); another epoch, too old, too new or malformed gives `resync` and never an error or a panic | ok |
| SSE framing | An agent-written title or status injects `\n\nevent: ...` and forges a frame | `data` is serialized once to one line of JSON (serde escapes newlines). `id` and `event` are built by the daemon. Titles are escaped and cut by C2 | ok |
| Event payloads | New untrusted text or a secret in an event | Payloads reuse `IssueRef`, `Run`, the station states and `KitchenState`, already served and marked `x-fogon-untrusted`. `collector.failed.message` is the `quote`d line `health` serves (FOGO-89 security: no token, no title) | ok (N1) |
| Daemon memory | Slow or many clients | Shared 256-slot channel, 1,024-event ring, a cursor per client, `Lagged` gives `resync` (AC24, in process) | ok (N2) |
| Ordering and integrity | Lost or duplicated events at resume | `subscribe` copies the replay and creates the receiver under one lock (spec "Event log") | ok |
| Agent-writable upstream data | An agent floods status changes or runs to flood the stream | Each change is one event; the ring and the channel bound the backlog; clients resync | ok |
| Collector availability | A bad usage row makes every cycle fail | Token sums are new in the board read | N3 |
| Daemon lifecycle | A connected client keeps the daemon from stopping | "The stream ends when the daemon stops (as C1 does for the server)" | **F1** |

### Blocking findings

**F1. An open event stream stops `fogond` from shutting down. The spec's mechanism does not do what it says.**
Spec "`GET /v1/events`", last bullet. `fogon-daemon/src/main.rs:275-282` (C1, on `develop`).

- C1 stops the server with `axum::serve(...).with_graceful_shutdown(stop)`. That stops accepting connections, then
  **waits for the connections that are open to finish**. An SSE response never finishes: the keep-alive keeps it
  open for as long as the client stays connected. C1 has no way to end a response, so "as C1 does for the server" is
  not true for streams.
- Impact: once the desktop app or any token holder has `/v1/events` open, `SIGINT` or `SIGTERM` does not stop the
  daemon:
  - the API, behind the bearer token, keeps serving after the human asked it to stop;
  - `remove(&file, &connection.token)`, which deletes the connection file, never runs;
  - the collector is aborted only after `serve` returns, so it keeps calling Multica too.
  A supervisor then sends `SIGKILL`. That leaves the connection file with the dead daemon's token: the stale-file
  case FOGO-85 accepted only as a rare residual risk (N5). With C3 it would happen every time a client is connected.
- No AC tests a shutdown with an open stream, so the gap would get through every later gate.
- **Expected fix:**
  - The spec states the mechanism. For example, the stop signal also triggers a shutdown token or a `watch` that
    every stream observes (`take_until`, or a `select!` in the hand-written `Stream`). On stop, each stream ends its
    response, and only then does graceful shutdown wait for connections.
  - A new AC (in AC25 or its own) with a binary test: with a stream open (and one that is idle apart from
    keep-alives), `SIGTERM` makes `fogond` exit within a stated bound (for example 5 seconds), the connection file
    is removed, and the client sees the stream end.

### Non-blocking findings

- **N1 (AC25). Write the AC14 extension into the AC.** "Inputs, trust boundaries and secrets" says that AC14 (no
  response or event holds the Multica or API token) "is extended to it in AC25's emulator test". The text of AC25
  does not say so, and neither does "Testing". Add it to AC25: every frame of the emulator stream, `collector.failed`
  included, holds neither token. I will check this test at `security_review`.
- **N2 (`/v1/events`). Cap the number of open streams.** Each stream costs a task, a socket and a broadcast
  receiver, and nothing limits how many there are. Only a token holder on loopback can open one, so this is
  hardening. A small cap (for example 32), with `503` and a fixed message above it, keeps a looping reconnect bug in
  the app from exhausting file descriptors.
- **N3 (AC21c). Token sums must not break the board read.**
  - SQLite `SUM` over integers raises "integer overflow" instead of wrapping. One extreme or corrupt `metric_usage`
    row would then fail every cycle (`collector.failed` forever, `kitchen/state` and `service` `500`).
  - The contract's `Tokens` fields have `minimum: 0`, so a negative upstream value would break the contract.
  - Expected: one grouped query, not one per run. Use saturating or clamped sums (for example `TOTAL` cast with a
    clamp, or saturating arithmetic in Rust), never below 0. Add an adapter test with a huge value and a negative
    value.
- **N4 (observation, C2).** The board read loads every run and issue of the scope on every cycle, and C3 now keeps a
  full snapshot of them in memory. Memory and cycle time grow with history, not with what is live. This is not
  exploitable today and not C3's to fix. Note it for C4's paging work.

### Scanners

Not applicable at design review; the `security` workflow runs on the implementation pull request.
