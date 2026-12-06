# ADR 0015: The `fogond` local API — HTTP framework, event stream, authentication and first writes

Status: proposed
Date: 2026-12-06
Issue: FOGO-85 (spec: `.fogon/specs/FOGO-85.md`, contract: `.fogon/contracts/fogond.yaml`)
Deciders: the human (D39: a new framework and new production dependencies). The Architect recommends; the Chief of
Staff presents the options.

## Context

The basic desktop app (Tauri 2 + React) is next on the Phase 2 roadmap (D56). D26 and D47 say the React UI talks to
`fogond` only through its API (HTTP plus WebSocket), never through Tauri commands, so the same UI can later be served
as a web page by `fogond` in server mode. D41 says the daemon exposes the same `fogon-core` use cases the CLI runs in
process. D47 already fixes the security envelope: a secret token that `fogond` writes to a file only the user can
read, listening on `127.0.0.1` only (outside server mode), and refusing requests whose `Origin` or `Host` is not the
expected one.

`fogon-daemon` today only parses its arguments; it depends on `clap` alone. What it needs that the workspace lacks:
an HTTP server with routing, JSON bodies and a streaming response, and a source of random bytes for the token.
`tokio` (1.54.1), `hyper` (1.13.0, client side), `hyper-util`, `tower`, `http`, `futures-util` and `tokio-stream`
are already in `Cargo.lock` through `reqwest` and `sqlx`.

This ADR has four decisions. Decisions 1 and 2 add production dependencies (D39) and need the human. Decision 3
applies D47 and records the details. Decision 4 is the v1 scope the issue asks the ADR to settle.

The dependency trees below were resolved in a scratch copy of `develop` at `4a39e15` with `cargo add` (no build, no
code of the candidates run), then `cargo tree -e normal` and `cargo deny check licenses` against the project's
`deny.toml`.

## Decision 1: HTTP server framework

### Option A (recommended): `axum` 0.8.9, minimal features

`axum = { version = "0.8.9", default-features = false, features = ["http1", "tokio", "json", "query"] }`

- New crates in `Cargo.lock` (8): `axum` 0.8.9 (MIT), `axum-core` 0.5.6 (MIT), `matchit` 0.8.4
  (**MIT AND BSD-3-Clause**), `httpdate` 1.0.3 (MIT OR Apache-2.0), `mime` 0.3.18 (MIT OR Apache-2.0), `ryu` 1.0.23
  (Apache-2.0 OR BSL-1.0, already allowed through the `Apache-2.0` alternative), `serde_path_to_error` 0.1.20
  (MIT OR Apache-2.0), `serde_urlencoded` 0.7.1 (MIT/Apache-2.0). Everything else it uses (`hyper`, `hyper-util`,
  `tower`, `http`, `http-body-util`, `sync_wrapper`, `futures-util`) is already in the tree.
- License gate: `cargo deny check licenses` **rejects `matchit` 0.8.4** (`BSD-3-Clause` is not in `allow`). It needs a
  crate exception in `deny.toml`, like the ones `subtle` and `encoding_rs` already have:
  `{ allow = ["BSD-3-Clause"], crate = "matchit" }`. `deny.toml` belongs to DevOps.
- Pros: routing, typed path and query extraction, JSON, Server-Sent Events (`axum::response::sse`) and middleware
  (`axum::middleware::from_fn`) come built in, so the code Fogón writes and reviews is the API, not an HTTP server.
  It is the Tokio team's framework, on the same `hyper`/`tower` stack already in the tree; it is the most used Rust
  web framework, with the largest set of examples. Its `ws` feature can add WebSocket later without changing
  framework.
- Cons: 8 new crates and one license exception. `axum` is pre-1.0: a 0.9 upgrade can change APIs (0.7 → 0.8 changed
  the path syntax). Pinned to 0.8.9 and upgraded on purpose.

### Option B: `hyper` 1 server directly, no framework

`hyper = { version = "1.13.0", features = ["server", "http1"] }`, `hyper-util = { version = "0.1.21", features =
["server", "tokio", "http1"] }`, `http-body-util = "0.1.5"`.

- New crates in `Cargo.lock` (1): `httpdate` 1.0.3. `hyper`, `hyper-util` and `http-body-util` become direct
  dependencies with new features. License gate: passes with no change.
- Pros: the smallest tree; no license exception; `hyper` is 1.x and stable.
- Cons: Fogón writes and maintains its own router, path and query parsing, JSON body limits, error mapping and the
  SSE framing (estimated 250 to 350 more production lines, and more security-relevant code for the CISO to review).
  The second part of the app (more screens, writes) grows that hand-made layer.

### Option C: `actix-web` 4

- Pros: mature and fast; stable 4.x.
- Cons: its own actor-style runtime on top of Tokio, a large tree that shares little with what is already in the
  lock file (its own HTTP stack, not `hyper`), and more features than a local API needs. Not resolved further; listed
  so the choice is visible.

### Recommendation

Option A. The token and `Origin`/`Host` checks, the error model and the event stream are the parts where a mistake is
a security bug; with `axum` they are small middleware and handlers on a widely reviewed router instead of a hand-made
HTTP layer. The cost is 8 crates that are mostly tiny, and one license exception of the same kind the project already
grants (`subtle`, `encoding_rs`).

## Decision 2: live updates — Server-Sent Events or WebSocket

The app needs a stream of changes (runs starting and finishing, status changes); it sends nothing back on it.

### Option A (recommended): Server-Sent Events, read with `fetch`

`GET /v1/events` answers `text/event-stream`. The app reads it with `fetch` and a stream reader, so it sends the same
`Authorization: Bearer` header as every other request (the browser `EventSource` API cannot send headers, so the
app does not use it).

- New production dependencies: `tokio-stream` 0.1.19 (MIT, already in the tree through `sqlx`) becomes a direct
  dependency with its `sync` feature, to turn a `tokio::sync::broadcast` receiver into the response stream. No new
  crate.
- Pros: plain HTTP: one authentication path, one middleware, `curl -N` can show it in the demo; one-way is all the
  app needs; built into `axum`. D47 says "HTTP/WebSocket": SSE is HTTP, so this stays inside D47.
- Cons: one-way only; if the app ever needs to send messages on the same channel (a terminal, D30's `xterm.js`
  views), that feature adds a WebSocket endpoint.

### Option B: WebSocket

- Needs `axum`'s `ws` feature (adds `tokio-tungstenite`, `tungstenite`, `sha1`, `base64` and more; not resolved
  because not recommended).
- Cons: a browser cannot put an `Authorization` header on a WebSocket handshake, so the token travels in a
  subprotocol header or in a first message: a second authentication path to get right. Bidirectional, which v1 does
  not use.

### Option C: the app polls

- No new code in the daemon; the app calls the list endpoints every few seconds. Every app window multiplies the
  load on the daemon, and changes show late. The issue asks for a stream.

### Recommendation

Option A.

## Decision 3: authentication and binding (applies D47)

### Option A (recommended): loopback TCP, a bearer token from a user-only file, `Host` and `Origin` allow-lists

- Binds `127.0.0.1` only, on an ephemeral port by default (`--port` sets a fixed one). There is no option to bind
  another address in v1; server mode is out of scope.
- At every start it draws a new token (32 bytes from the OS random source, written as 64 hex characters) and writes
  `~/.fogon/fogond.json` (`url`, `token`, `pid`, `started_at`) with mode `0600`, refusing to write it when
  `~/.fogon` is not owned by the user or is writable by group or others. It deletes the file on a clean stop. A token
  never outlives its daemon process.
- Every request must carry `Authorization: Bearer <token>`, compared in constant time. The `Host` header must be
  `127.0.0.1:<port>` or `localhost:<port>` (DNS rebinding). An `Origin` header, when present, must be in the allow-
  list: `tauri://localhost`, `http://tauri.localhost` and `https://tauri.localhost` (the Tauri 2 webview on macOS and
  Linux, and on Windows), plus any `--allow-origin` given at start (the Vite dev server). A request without `Origin`
  (the CLI, `curl`) is accepted when its token is valid. CORS answers only allowed origins, never `*`, never with
  credentials.
- Writes need `Content-Type: application/json`, which forces a CORS preflight in a browser: a page that is not on the
  allow-list cannot send one even before the token check.
- The Tauri app reads the file with its Rust side (a desktop concern, allowed by D47) and gives the URL and token to
  the webview.
- New production dependency: `getrandom` 0.4.3 (MIT OR Apache-2.0, already in the tree through `uuid` and
  `tempfile`) becomes a direct dependency, default features. No new crate. Constant-time comparison is a few lines
  in the daemon, not a crate.

### Option B: a Unix domain socket

- Pros: the file system permissions of the socket are the authentication; no token, no `Origin` problems.
- Cons: a webview's `fetch` cannot reach a Unix socket, so the app would need a Tauri command to proxy every request,
  which D47 forbids; it does not work on Windows the same way, and the mobile app and server mode need TCP anyway.

### Recommendation

Option A. It is D47 written down; Option B is listed because the issue names it.

## Decision 4: memory approve and reject in v1

### Option A (recommended): yes, approve and reject are in v1; `forget` is not

- `POST /v1/memory/proposals/{id}/approve` and `/reject` call the same `MemoryPort` (`fogon-markdown-memory`) as
  `fogon memory approve` and `reject`, so every decision is the same single commit in the memory repo, with the same
  message.
- Pros: memory review is the human's most frequent chore and the first screen where the app saves a trip to the
  terminal; the use cases already exist, so it is little code (about 150 lines).
- Cons: the first write path; it needs the CSRF protections of Decision 3 to be right, which v1 needs anyway.

### Option B: read-only v1

- The app shows proposals and diffs; the human copies the `fogon memory approve <id>` command.
- Smaller v1 by about 150 lines; the app's memory screen feels unfinished.

### Recommendation

Option A, as the last part of the split, so the read-only parts can land and be used first.

## Decision

Pending the human's choice. The Architect recommends 1A, 2A, 3A and 4A.

## Consequences

If 1A, 2A, 3A and 4A are accepted:

- `fogon-daemon` gets these direct production dependencies, exact versions and features:
  - `axum = { version = "0.8.9", default-features = false, features = ["http1", "tokio", "json", "query"] }` (new)
  - `tokio-stream = { version = "0.1.19", default-features = false, features = ["sync"] }` (already in the tree)
  - `getrandom = "0.4.3"` (already in the tree)
  - `tokio` (workspace) with features `rt-multi-thread`, `net`, `sync`, `time`, `signal`, `macros`
  - existing workspace crates: `serde`, `serde_json`, `thiserror`, `fogon-core` and the adapters it wires
    (`fogon-yaml`, `fogon-multica`, `fogon-sqlite`, `fogon-keyring`, `fogon-markdown-memory`).
  - The Developer adds them to `[workspace.dependencies]` with a comment naming this ADR, as the other entries do.
- `deny.toml` needs `{ allow = ["BSD-3-Clause"], crate = "matchit" }` before the first part merges: an
  infrastructure sub-issue for DevOps.
- `axum` is pinned; an upgrade to 0.9 is its own change with a CISO look at the middleware.
- The event stream is one-way; terminals in the app (later) add a WebSocket endpoint and its own authentication
  design.
- Server mode (binding beyond loopback, TLS, remote clients) needs a new ADR; nothing in v1 prepares it beyond the
  allow-lists being configurable.
