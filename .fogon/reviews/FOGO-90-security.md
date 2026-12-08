# FOGO-90 security review (CISO)

## Pass 1: PR #107, head `d414e73`: **approved**

I reviewed:
- `gh pr diff 107`, all 24 files, with the production code read in full: `fogon-daemon` (`app.rs`, `main.rs`,
  `events.rs`, `sse.rs`, `engine.rs`), `fogon-sqlite/src/metrics.rs` and `fogon-core/src/metrics/domain/board.rs`;
- the binary tests for AC25, AC25b and AC25c;
- the threat model and notes P1 to P5 in `.fogon/reviews/FOGO-90-design.md`.

QA report: `.fogon/reviews/FOGO-90-qa.md`, with its evidence in `.fogon/reviews/FOGO-90-qa/`. QA attached both files
to its verdict, and they passed the import checks:
- exactly one report, and every name matches the allowed pattern;
- UTF-8 text, under 2 MiB;
- each written byte for byte (checked with `git diff --no-index`).

QA marked AC22 to AC26b `PASS (CI)` by the human's decision on card `q-fogo-90-qa-sandbox` (`allowLocalBinding` stays
off, D74). The binary tests start the real `fogond` over TCP, and the human reran them on the host: 30/30 at `d414e73`.

### Scanners (CI, head `d414e73`)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 47981546533 | pass |
| semgrep (`p/default`) | 47981546533 | pass |
| trivy | 47981546533 | pass |

The other required checks (architecture, coverage, deny, lint, test) passed in run 47981546434. No high or critical
result.

### Design notes, checked in the code

| Note | Where | Verdict |
| --- | --- | --- |
| F1: streams end on stop | `main.rs` `serve`: the shutdown future sends `true` on the `watch`, then calls `notify_one`. A separate branch of `select!` waits on that `Notify` and then for `STOP_BACKSTOP` (5 s), on its own timer. When the backstop wins, the server future is dropped and `run` still aborts the collector and calls `remove(&file, ...)`. `sse.rs` `stopped()` uses `wait_for`, which checks the current value first, so a stream opened after the stop ends at once (P1). Both `send` and the live loop select on it. AC25b covers normal and setup mode: exit 0 in under 5 s, file gone, end of stream at the client | ok |
| N1: no token in frames | `ac25_..._carry_no_secret` checks the raw stream against the seed secret and the API token (api.rs:1596) | ok |
| N2 + P2: at most 32 streams | `events.rs` `open_stream` takes a slot with one atomic `try_update`. It is called after the envelope (token checked first). `StreamGuard` moves into the `pump` task and is dropped when the task ends. `pump` returns on `tx.closed()`, so a client that disconnects while idle frees its slot. AC25c drops a stream that had only read `hello`, and a new one is accepted | ok |
| N3: token sums | `scope_tokens`: one read over the scope. A negative value counts as 0 (`u64::try_from(..).unwrap_or(0)`), sums use `saturating_add` capped at `RunTokens::MAX = i64::MAX`, and `total` is capped too | ok |

### Manual review against the threat model

- **Authorization.** Both new routes are in the same `Router` behind the `envelope` layer, so `Host`, `Origin` and the
  bearer token are checked before the handler. The `503` and the stream are only reachable with the token.
- **Resume id.** The header wins. A header that is not UTF-8 becomes `"\0"`, so the stream gets `resync`. Before any
  parse, `resume_point` checks: 8 lowercase hex characters, 1 to 19 digits, and this daemon's epoch. With at most
  19 digits, `after + 1` cannot overflow. The window is `first - 1 <= n <= last`. Every bad case gives `resync`, never
  an error or a panic, and the unit test covers each one.
- **Frame injection.** `data` is `serde_json::Value::to_string()`, one line with newlines escaped. `event` is a
  `&'static str`, and `id` is built from the epoch and a `u64`. Agent-written titles and statuses cannot add a frame.
- **Data exposure.** Payloads are built from `IssueRef`, `RunView`, the station states and `KitchenState`, the same
  data the read models already serve. `collector.failed.message` is the same `quote`d line `health.last_error`
  serves. A failed board read is the fixed text `the state could not be read`. `kitchen/state` answers `500` with
  the fixed message too.
- **Memory.** The ring holds at most 1,024 events (`pop_front`) and the broadcast channel 256. Each client has a
  16-frame `mpsc` and a cursor. A client that does not read blocks only its own `pump` task. When that receiver
  falls behind, it gets `resync`. The `std::sync::Mutex` is never held across an `.await`, and a poisoned lock is
  recovered.
- **The stored role.** An unknown `metric_runs.role` makes the board read fail, and with it the cycle. The role is
  written only by `assign_role` from the local config, not by the orchestrator, so this is not an input an agent
  controls.
- **New dependency.** `tokio-stream` 0.1.19 with default features off, approved in ADR 0015. It was already in
  `Cargo.lock` as a transitive dependency (+1 line), and `deny` passed.

### Non-blocking findings

- **S1 (test gap). The backstop path has no test.** AC25b ends through the `watch`, so the 5-second branch of
  `select!` never runs in a test. I checked the code by reading it (above). A test that keeps a stream from ending
  (for example, a body stalled in `send`) would prove it. It is low value now, because every stream observes the
  stop.
- **S2 (protocol, not security).** After a `Lagged`, the `resync` frame carries the newest id. The stream then
  continues with older events still in the channel, so ids go backwards within that stream. Any client that
  refetches on `resync` ends up correct. The spec allows it ("continues with the next event it receives"), and AC24
  checks it. A clearer behavior for the app would be to skip events up to the `resync` id. That is for the
  Architect to decide later, not a defect.
- **S3. Design notes P3 to P5 are still not carried into the sibling issues** (descriptions checked today):
  - FOGO-113 (C1 hardening) does not name the 32-stream cap. Its connection cap and timeouts must stay above it and
    must not cut a streaming body (P3).
  - FOGO-96 (CH1) still says it bumps `info.version` to `1.1.0`. After this PR it is `1.2.0` (P4).
  - FOGO-91 (C4) does not carry N4, the board read growing with history (P5).

  These are edits to other issues' descriptions, which the CISO cannot make. The Chief of Staff or the Architect
  should make them before those parts start. I will treat P3 as blocking at FOGO-113's design review if it is still
  missing then.

No blocking findings.
