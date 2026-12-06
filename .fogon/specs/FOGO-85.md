# FOGO-85: `fogond` local API v1 for the desktop app

Revision 1 (2026-12-06). Depends on ADR 0015 (`Status: proposed`): this spec assumes its recommended options 1A, 2A,
3A and 4A and is updated when the human decides. Contract: `.fogon/contracts/fogond.yaml` (OpenAPI 3.1, version
`1.0.0`).

## Problem

The basic desktop app (Tauri 2 + React) is next in Phase 2 (D56). D26 and D47 require that its UI reads and changes
everything through `fogond`'s API, never through Tauri commands and never by calling Multica itself. Today
`fogond` only parses its arguments, and the CLI runs the `fogon-core` use cases in process (D41). The app's first
screens need a small, read-mostly local API that exposes those same use cases, plus a stream of changes so the app
does not poll.

## Scope

v1 serves what the first app screens need:

1. **Kitchen:** the factory of `factory.yaml` (orchestrator URL and workspace, projects, agents, runtimes) and the
   `doctor` checks.
2. **Work:** the issues of a project as last collected from Multica (key, workflow status, times) with their latest
   runs, and every run of one issue (agent, role, status, times, tokens).
3. **Stats:** the `fogon stats --json` document (`fogon.stats/v1`) for a period.
4. **Memory:** pending proposals, one proposal with the diff it would make, approve and reject (ADR 0015, 4A).
5. **Live updates:** a Server-Sent Events stream: issues appearing, status changes, runs starting and finishing,
   memory decisions, collector failures and recoveries.

`fogond` runs as the human's user, on their machine, on `127.0.0.1`, with the security envelope of D47 (ADR 0015,
3A).

## Non-goals (v1)

- **Gate verdicts (`.fogon/reviews/`).** They live in each project's home repo on GitHub; `fogond` has no checkout
  of it and no GitHub adapter. A later issue adds them (a local clone or the forge API, with its own design).
- **Issue titles and comments.** `fogon-multica`'s usage adapter deliberately reads no titles or comments (only the
  contract fields, see `crates/fogon-multica/src/usage.rs`). Showing titles changes what Fogón keeps from Multica and
  needs its own CISO review; the app shows the issue key and links to Multica.
- **Server mode:** binding beyond loopback, TLS, remote or mobile clients, serving the React app from `fogond`.
- **Other writes:** `sync`, `adopt`, `forget`, `memory forget`, `login`, `init`. The CLI keeps them.
- **`doctor --host`:** host checks need the agents' user; the daemon runs as the human. The report says they were
  skipped, as the CLI does.
- **Hot reload of `factory.yaml`:** a change needs a daemon restart.
- **Running as a service** (launchd, systemd) and the CLI talking to the daemon (D41 stays as it is).
- **Event replay:** the stream has no history; a client that reconnects refetches the lists.

## Design

### Shape

- `fogon-daemon` stays a thin entry point (D42). It wires the same adapters the CLI wires (`fogon-yaml`,
  `fogon-multica`, `fogon-sqlite`, `fogon-keyring`, `fogon-markdown-memory`) into the same `fogon-core` use cases. The
  wiring (locate and load `factory.yaml`, read the token, open the state) is repeated in the daemon: an entry point
  cannot depend on another entry point (`scripts/check_architecture.py`, rule 3), and wiring holds no rules. Every
  rule (what a status change is, what goes into a report, how a proposal is applied) lives in `fogon-core`.
- New code in `fogon-core` (pure, unit-tested with fakes):
  - `metrics::application::board`: the work view use case, reading a new `MetricsStore` method.
  - `metrics::domain::changes`: `fn changes(before: &Board, after: &Board) -> Vec<WorkEvent>`, the diff that becomes
    the event stream.
  - `metrics::application::stats_document`: the `fogon.stats/v1` document as a `serde::Serialize` type, moved out of
    `fogon-cli/src/stats.rs` so the CLI and the daemon print the same object from one definition (the CLI's
    `--json` output does not change).
- New in `fogon-sqlite`: the board reads, and a busy timeout so the CLI and the daemon can use the state at the same
  time.

### Process and options

`fogond [--config PATH] [--state PATH] [--memory PATH] [--port N] [--poll-interval SECONDS] [--allow-origin ORIGIN]...`

- `--config`, `--state`, `--memory`: same meaning and defaults as the CLI (`./factory.yaml`, else
  `~/.fogon/factory.yaml`; `$FOGON_STATE_PATH`, else `~/.fogon/state.db`; `$FOGON_MEMORY_PATH`, else
  `~/.fogon/memory`).
- `--port`: default `0` (the OS picks a free port). `--poll-interval`: default `30`, accepted `10` to `600`.
- `--allow-origin`: an exact origin (`scheme://host[:port]`, no path) added to the default allow-list; repeatable.
- Start order: parse options → load and validate `factory.yaml` → read the Multica token (keychain or the variable
  the file names) → open the state → bind → write the connection file → serve → start the collector.
  Any failure before serving prints one `error:` line on stderr and exits 1 (2 for a usage error), and writes no
  connection file.
- Stop: on `SIGINT` or `SIGTERM`, stop accepting, end open event streams, delete the connection file, exit 0.

### Connection file

`~/.fogon/fogond.json`, mode `0600`, one JSON object:
`{"schema": "fogon.daemon/v1", "url": "http://127.0.0.1:<port>", "token": "<64 hex>", "pid": <n>, "started_at": "<RFC 3339>"}`.

- Written only after the bind succeeds, by writing a temporary file with mode `0600` in the same directory and
  renaming it over the old one (never readable by others, even for a moment).
- Refused (exit 1) when `~/.fogon` is not a directory owned by the user, or is writable by group or others.
- When the file already exists and a TCP connection to its `url` succeeds within 500 ms, `fogond` exits 1 with
  `error: fogond is already running at <url>`. Otherwise the stale file is replaced.
- The token is new at every start: 32 bytes from `getrandom`, lowercase hex.

### Request checks (every request, in this order)

1. `Host` must be exactly `127.0.0.1:<port>` or `localhost:<port>` → else `403 host_not_allowed`.
2. `Origin`, when present, must equal an allowed origin (defaults `tauri://localhost`, `http://tauri.localhost`,
   `https://tauri.localhost`, plus `--allow-origin`) → else `403 origin_not_allowed`. The literal `null` origin is
   never allowed.
3. `OPTIONS` from an allowed origin is a CORS preflight: `204` with `Access-Control-Allow-Origin: <origin>`,
   `Access-Control-Allow-Methods: GET, POST`, `Access-Control-Allow-Headers: authorization, content-type`,
   `Access-Control-Max-Age: 600`, `Vary: Origin`. No token needed for a preflight.
4. `Authorization: Bearer <token>`, compared in constant time → else `401 unauthorized` with
   `WWW-Authenticate: Bearer`.
5. `POST` must have `Content-Type: application/json` → else `415 unsupported_media_type`; body at most 4 KiB →
   else `413 payload_too_large`.

Every response: `Content-Type: application/json` (or `text/event-stream`), `Cache-Control: no-store`,
`X-Content-Type-Options: nosniff`, and, for an allowed `Origin`, `Access-Control-Allow-Origin: <origin>` and
`Vary: Origin`. `Access-Control-Allow-Credentials` is never sent.

Errors are `{"error": {"code": "<snake_case>", "message": "<one line>"}}`. A message never contains a token, a
keychain value, or a file's content.

### Collector and events

- A background task runs `collect_usage` (incremental, as `fogon stats` without `--full`) every poll interval, then
  reads the board of every project of `factory.yaml` and computes `changes(previous, current)`.
- The first successful cycle sets the baseline and emits nothing. Each later cycle emits one event per change.
- A failed cycle keeps the previous board; the first failure of a streak emits `collector.failed` with the error's
  one-line message, and the next success emits `collector.recovered`. The interval does not change on failure.
- Events are broadcast to every open `/v1/events` stream (`tokio::sync::broadcast`, capacity 256). A stream that
  falls behind gets one `resync` event and continues from the newest event; the client refetches its lists.
- Event ids are a counter per daemon process, from 1. `Last-Event-ID` is ignored; a new stream starts with a
  `hello` event carrying `started_at` and the newest id, so a client knows to refetch after a restart.
- A comment line (`: keep-alive`) is sent every 15 seconds.
- Event types and payloads are in the contract (`components.schemas.Event`): `hello`, `issue.added`,
  `issue.status_changed`, `run.started`, `run.finished`, `memory.decided`, `collector.failed`,
  `collector.recovered`, `resync`.
- `run.started`: a run that is new to the board or whose `started_at` became set, and that is in flight.
  `run.finished`: a run whose status became final (`completed`, `failed`, `cancelled`). A run that appears already
  final emits only `run.finished`.

### Endpoints (v1; full schemas in the contract)

| Method and path | Use case | Notes |
| --- | --- | --- |
| `GET /v1/health` | none | version, `started_at`, collector state (last success, last error) |
| `GET /v1/kitchen` | `factory::load` | orchestrator `url` and `workspace` (never the token or its source), projects, agents, runtimes |
| `GET /v1/doctor` | `run_doctor` (no host target) | contacts Multica; one doctor at a time (a second request waits) |
| `GET /v1/projects/{project}/issues` | `board` | issues of a project, newest activity first, with up to 5 latest runs each |
| `GET /v1/issues/{key}/runs` | `board` | every stored run of the issue, newest first, with tokens |
| `GET /v1/stats?since&until` | `usage_report` | `fogon.stats/v1`; RFC 3339 only; default the last 7 days; `collection` is the last collector cycle |
| `GET /v1/memory/proposals?role` | `MemoryPort::inbox` | pending and unreadable proposals |
| `GET /v1/memory/proposals/{id}` | `MemoryPort::preview` | the proposal, the file, a unified diff or why approval would refuse |
| `POST /v1/memory/proposals/{id}/approve` | `MemoryPort::approve` | one commit, as the CLI |
| `POST /v1/memory/proposals/{id}/reject` | `MemoryPort::reject` | body `{"reason": "..."}`, 1 to 500 characters |
| `GET /v1/events` | collector | `text/event-stream` |

Memory writes are serialized inside the daemon (one at a time). A concurrent `fogon memory` from the terminal is
handled by the memory repo's own checks (a proposal already decided is "no pending proposal").

### Untrusted text

Everything that comes from Multica (ids, keys, statuses) or from files agents write (memory proposals and
`MEMORY.md`) is untrusted. The daemon:

- returns it as JSON strings only (never HTML), with hidden and format characters shown as `<U+XXXX>` by the same
  `escape_hidden` the CLI uses (CISO F1 on the memory CLI: the human sees what the models read);
- marks those fields in the contract with `x-fogon-untrusted: true`. The app must render them as text, or as
  markdown with raw HTML disabled and links not followed automatically. That rule is the desktop app's to test.

### Data model

No new tables. `fogon-sqlite` adds:

- `MetricsStore::board(scope, project_remote_id, runs_per_issue) -> Vec<BoardIssue>` and
  `MetricsStore::issue_runs(scope, issue_key) -> Option<Vec<StoredRun>>`, reading `metric_issues`, `metric_runs` and
  `metric_usage`;
- a busy timeout of 5 seconds on its connections.

`BoardIssue { id, key, status, updated_at, last_activity_at, runs: Vec<StoredRun> }`. An agent's name comes from
the state's agent mapping (Multica agent id → `factory.yaml` agent name); `null` when unknown.

### Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** HTTP requests on loopback (headers, path segments `{project}`, `{key}`, `{id}`, query `since`,
  `until`, `role`, JSON body `reason`); `factory.yaml`; the state database; the memory repo files; Multica responses
  (through `fogon-multica`, unchanged).
- **Boundaries:** (1) other local users and processes vs. the human's daemon: the `0600` connection file and the
  token; (2) web pages in any browser on the machine vs. the daemon: `Host`, `Origin`, CORS and the JSON content type
  on writes; (3) the app's webview vs. untrusted text: escaping in the daemon and text rendering in the app;
  (4) Multica vs. Fogón: unchanged from `fogon-multica`.
- **Secrets:** the API token (held in memory and in the `0600` file only; never logged, never in any response);
  the Multica token (read once at start, held only by `fogon-multica`, never in a response, log or error).
- **Path segments** are parsed into their domain types (`Name`, `IssueKey`, `ProposalId`, `RoleId`) before any
  lookup; a value that does not parse is `404 not_found`, never a file path.
- **Residual risk:** a stale connection file after a crash names a port another local user could then bind; the app
  would send the old token to that process. The old token is worthless (a new daemon has a new token), but the
  impostor could show the app false data. Accepted for v1; the app shows the daemon's `started_at` and `pid`.

## Acceptance criteria

Every AC is checked by a test through the crate's public interface or by running the binary (`crates/fogon-daemon/
tests/`, against `fogon-multica-emulator` and temporary directories).

**Part 1 — server, security envelope, health, kitchen**

- AC1. `fogond` with a valid `factory.yaml` listens on `127.0.0.1` only and writes `~/.fogon/fogond.json` with mode
  `0600`, `schema` `fogon.daemon/v1`, its `url`, a 64-character lowercase hex `token`, its `pid` and `started_at`.
- AC2. Two starts give two different tokens; the file of the first start no longer works for the second.
- AC3. With `~/.fogon` writable by group or others, or not owned by the user, `fogond` exits 1 and writes no file.
- AC4. With a connection file whose `url` accepts TCP connections, a second `fogond` exits 1 with
  `error: fogond is already running at <url>`; with a file whose `url` refuses connections, it starts and replaces it.
- AC5. With an invalid `factory.yaml` or no Multica token, it exits 1 (2 for a usage error) with one `error:` line
  and writes no file. Invalid `--poll-interval` (9, 601, `x`) or `--allow-origin` (with a path, `null`, `*`) is a
  usage error (exit 2).
- AC6. On `SIGTERM` it exits 0 and the connection file is gone.
- AC7. Without `Authorization`, with a wrong token, or with a token of a different length, every endpoint answers
  `401 unauthorized` with `WWW-Authenticate: Bearer`.
- AC8. `Host: evil.example:<port>` or `Host: 127.0.0.1:<other port>` answers `403 host_not_allowed`, even with a
  valid token.
- AC9. `Origin: https://evil.example` or `Origin: null` answers `403 origin_not_allowed`, even with a valid token;
  `Origin: tauri://localhost`, `http://tauri.localhost`, `https://tauri.localhost` and an `--allow-origin` value are
  accepted and echoed in `Access-Control-Allow-Origin` with `Vary: Origin`; a request without `Origin` and a valid
  token is accepted and has no `Access-Control-Allow-Origin`.
- AC10. A preflight `OPTIONS` from an allowed origin answers 204 with the headers of "Request checks"; from any other
  origin, 403. No response ever has `Access-Control-Allow-Origin: *` or `Access-Control-Allow-Credentials`.
- AC11. Every response has `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`; every error body matches
  the contract's `Error` schema.
- AC12. `GET /v1/health` answers the version of the binary, `started_at`, and a `collector` object.
- AC13. `GET /v1/kitchen` answers the orchestrator `url` and `workspace`, every project (name, repos with `home`,
  team), every agent (name, display name, role, provider, runtime), every runtime (name, kind, machine), in file
  order. It has no `personality` field.
- AC14. With a known Multica token (seeded in the test keychain and, separately, in the environment variable the file
  names), no response body of any endpoint and no line on stdout or stderr contains it, and no response body
  contains the API token.

**Part 2 — the work: collector, board, runs, doctor**

- AC15. After the first collector cycle against the emulator, `GET /v1/projects/{project}/issues` lists every issue
  of that project with `key`, `status`, `updated_at`, `last_activity_at`, newest `last_activity_at` first, each with
  at most 5 runs, newest first.
- AC16. `GET /v1/issues/{key}/runs` lists every stored run of the issue with `agent` (the `factory.yaml` name, or
  `null` when unmapped), `role`, `status`, `created_at`, `started_at`, `completed_at`, `in_flight` and token counts.
- AC17. An unknown project name or issue key, or one that fails its domain type (`../x`, 300 characters), answers
  `404 not_found`. Before the first successful cycle, the issue list is empty and `health.collector.last_success_at`
  is `null`.
- AC18. `GET /v1/doctor` answers every check with `name`, `status` (`passed`, `failed`, `skipped`) and `detail`, the
  notes, and `healthy`, matching `fogon doctor` for the same `factory.yaml` and emulator.
- AC19. While the daemon collects, `fogon stats --no-collect` on the same state succeeds (busy timeout).
- AC20. When the emulator stops answering, `health.collector.last_error` holds a one-line message and the board keeps
  the last good data; when it answers again, `last_error` is `null`.

**Part 3 — events and stats**

- AC21. (Core, unit) `changes` emits `issue.added` for a new issue, `issue.status_changed` with `from` and `to` for a
  status change, `run.started` for a new in-flight run or one whose `started_at` became set, `run.finished` for a run
  that became final, and only `run.finished` for a run that appears final; equal boards give no events.
- AC22. `GET /v1/events` answers `text/event-stream` and first sends `hello` with `started_at` and `last_event_id`.
  After the emulator changes an issue's status and starts and completes a run, the stream carries
  `issue.status_changed`, `run.started` and `run.finished` with the contract's payloads, with increasing ids, within
  two poll intervals (tests use `--poll-interval 10` and a paused clock or the minimum interval).
- AC23. The first cycle emits no events. A failing cycle emits one `collector.failed` per failure streak, and the
  next success emits `collector.recovered`.
- AC24. A client that does not read while more than 256 events are emitted receives `resync` and then newer events;
  the daemon's memory does not grow with the backlog.
- AC25. A keep-alive comment arrives at least every 15 seconds on an idle stream.
- AC26. `GET /v1/stats?since=...&until=...` answers a `fogon.stats/v1` document equal to `fogon stats --no-collect
  --json` for the same period and state, except `collection`, which is the last collector cycle. Without `since` the
  period is the last 7 days. A `since` that is not RFC 3339, or `until` not after `since`, is `400 invalid_period`.
- AC27. `fogon stats --json` prints the same bytes as before the move to `fogon-core` (the CLI's existing JSON tests
  pass unchanged).

**Part 4 — memory**

- AC28. `GET /v1/memory/proposals` answers the pending proposals oldest first (id, role, kind, title, body, target,
  reason, agent, task, created_at) and the unreadable files (file, reason); `?role=` filters; an invalid role is
  `400 invalid_role`.
- AC29. `GET /v1/memory/proposals/{id}` answers the proposal, the file path, and either `diff` (unified diff) or
  `refusal` (why approval would refuse); an unknown or malformed id is `404 not_found`.
- AC30. `POST .../approve` applies the proposal in exactly one new commit of the memory repo with the same message
  `fogon memory approve` writes, answers the `Decided` object (role, kind, label, commit), and emits
  `memory.decided`; a proposal that breaks a rule answers `409 refused` with the reason and stays pending.
- AC31. `POST .../reject` with `{"reason": "..."}` deletes the proposal in one commit recording the reason, as
  `fogon memory reject`; a missing, empty or over-500-character reason is `400 invalid_reason`.
- AC32. A `POST` without `Content-Type: application/json` is `415`; with a body over 4 KiB, `413`; neither writes.
- AC33. Text fields from proposals and `MEMORY.md` show hidden and format characters as `<U+XXXX>` (a proposal body
  with U+202E and U+200B comes back escaped).

## Testing

- **Unit (`fogon-core`):** `changes` (AC21), the board use case with a fake `MetricsStore`, the stats document
  serialization (AC27 through the CLI's tests).
- **Adapter contract (`fogon-sqlite`):** `board` and `issue_runs` against a temporary database; the busy timeout with
  two connections.
- **Binary (`fogon-daemon/tests/`):** start `fogond` on a temporary `HOME` with `factory.yaml` pointing to
  `fogon-multica-emulator` and the test credential store; call it with `reqwest` (already a workspace dependency, as
  a dev-dependency) for AC1 to AC20 and AC22 to AC33. The SSE tests read the stream with a timeout.
- **Contract:** a test loads `.fogon/contracts/fogond.yaml` and checks that every route the daemon serves is in it,
  and the reverse (paths and methods), so the two cannot drift.
- **Coverage:** at least 80% of lines, as `make check` requires.

## Demo plan (first PR, Part 1)

In the PR description, with the output pasted:

1. Start the emulator with a seed of one workspace, one project, two issues and runs (the seed file is added to the
   daemon's test fixtures and reused here): `cargo run -p fogon-multica-emulator -- --seed <seed.json> --port 18080`.
2. A temporary `HOME` with `factory.yaml` pointing to `http://127.0.0.1:18080` and the token in the variable it
   names.
3. `HOME=$TMP cargo run -p fogon-daemon --bin fogond -- --allow-origin http://localhost:1420`.
4. `ls -l $TMP/.fogon/fogond.json` (shows `-rw-------`), then read `url` and `token` from it.
5. `curl -i $URL/v1/health -H "Authorization: Bearer $TOKEN"` → 200.
6. `curl -i $URL/v1/kitchen -H "Authorization: Bearer $TOKEN"` → 200, no token in the body
   (`| grep -c "$MULTICA_TOKEN"` prints 0).
7. `curl -i $URL/v1/health` → 401; with `-H "Origin: https://evil.example"` → 403; with
   `-H "Host: evil.example"` → 403; preflight `curl -i -X OPTIONS -H "Origin: tauri://localhost" ...` → 204.
8. `kill -TERM <pid>`; the file is gone.

Later parts add their own `curl` lines (`/v1/projects/fogon/issues`, `curl -N /v1/events` while the emulator changes
a status, approve and reject against a temporary memory repo).

## New production dependencies (ADR 0015, pending the human)

- `axum` 0.8.9 (`http1`, `tokio`, `json`, `query`): HTTP routing, JSON, SSE and middleware for the API.
- `tokio-stream` 0.1.19 (`sync`): turns the event broadcast into the SSE body (already in the tree).
- `getrandom` 0.4.3: the API token from the OS random source (already in the tree).
- `tokio` gains features `rt-multi-thread`, `net`, `sync`, `time`, `signal`, `macros` in `fogon-daemon`.
- License: `matchit` 0.8.4 (`MIT AND BSD-3-Clause`, via `axum`) needs a `deny.toml` crate exception (DevOps).

Dev-dependencies: `reqwest` (workspace) for the binary tests.

## Split (one behavior per sub-issue; created when ADR 0015 is accepted)

Each part is a pull request to `develop`. Order: after the QA parts (FOGO-80, FOGO-76, FOGO-77), then 1 → 2 → 3 → 4.
Estimates count production lines only (no tests, docs or lock file). No review findings are carried yet.

| Part | Behavior | ACs | Size estimate |
| --- | --- | --- | --- |
| 0 (DevOps) | `deny.toml` exception for `matchit` | `cargo deny check licenses` passes with the Part 1 tree | about 2 lines (config) |
| 1 | `fogond` serves health and kitchen behind the security envelope | AC1–AC14 | about 420 lines: options and start 70, connection file 70, request checks and CORS 110, errors and headers 40, health 30, kitchen 60, config wiring 40 |
| 2 | The work: collector loop, board and runs, doctor | AC15–AC20 | about 430 lines: core board use case 60, `fogon-sqlite` reads and busy timeout 130, collector loop and state 70, Multica wiring 50, two endpoints 70, doctor 50 |
| 3 | Live events and stats | AC21–AC27 | about 380 lines: core `changes` 100, broadcast and SSE endpoint 90, collector events 30, stats document moved to core 120, stats endpoint 40 |
| 4 | Memory review and decisions | AC28–AC33 | about 230 lines: inbox 50, preview and diff 50, approve 40, reject 40, write lock and event 30, mapping 20 |
