# ADR 0015: The `fogond` local API — HTTP framework, event stream, authentication, writes, GitHub, titles and chat

Status: accepted (2026-12-07, by Andrew, relayed on FOGO-85; recorded as D58, D59, D60 and D61 in `docs/DESIGN.md`)
Date: 2026-12-06 (revision 2: Andrew's app concept adds screens, human writes including merge, GitHub reads and
writes, and a resumable stream; Decisions 2 and 4 revised, Decisions 5 and 6 added. Revision 3, 2026-12-07: D57
puts the chat with the Chief of Staff in v1, Decision 7 added; Decision 6 decided by Andrew. Revision 4, 2026-12-07:
D60 picks 7B, Multica's native chat, from FOGO-108's evidence; Decision 10 added and decided by Andrew, D61)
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

The app concept (FOGO-85, 2026-12-06) makes the event stream the core of the API (the app animates from it), adds
a board, a live view of each agent's actions, a brigade view, a per-issue "pass" with PRs, CI status and gate
verdicts, and four human writes: memory approve/reject, send back, fire a ticket and merge.

This ADR has seven decisions. Decisions 1 and 2 add production dependencies (D39). Decision 3 applies D47 and records
the details. Decision 4 is which human writes v1 has. Decision 5 is how Fogón reaches GitHub (an external service
Fogón has not talked to directly before). Decision 6 changes what Fogón keeps from Multica (issue titles; decided).
Decision 7 is how the chat with the Chief of Staff (D57) reaches the orchestrator.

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
- Ordering, reconnection and a resume point, which the concept requires, come with SSE itself: every event has an
  `id` (`<epoch>-<seq>`, `epoch` random per daemon start), one appender gives the order, and a client that reconnects
  sends `Last-Event-ID`. The daemon keeps the last 1,024 events in memory and replays the ones after that id; when the
  id is from another daemon start or too old, it sends `resync` and the client reloads. No event is persisted:
  a restart costs one reload, and nothing about the stream needs a database. (The same resume design would have to
  be built by hand on a WebSocket.)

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

## Decision 4: human writes in v1

The concept asks for memory approve/reject, send back, fire a ticket and merge; onboarding reuses `fogon login` and
`fogon init project`, which also write.

### Option A (recommended): all six writes in v1, each its own sub-issue and CISO review, after the reads

- Memory approve/reject (`MemoryPort`, one commit each, as `fogon memory`), send back (the human's comment with a
  `fogon: verdict` header, then the workflow's return status), fire a ticket (a new issue in `todo`), merge (every
  linked PR through the human's `gh`, never `--admin`, then `done`), connect the orchestrator (`fogon login`), bring a
  project (`fogon init project`).
- Shared rules: the human's local session token, the JSON content type (browser preflight), the state the human saw
  (`expected_status`, PR head SHAs; `409 conflict` when it changed), an `Idempotency-Key` for creates, one write at a
  time per target, and the human's own identities (Multica token, `gh` session).
- Pros: the app does what the concept shows; every write reuses an existing use case or one upstream call; each
  lands and is reviewed alone, after the read parts it depends on.
- Cons: six write paths for the CISO; merge is the most sensitive (it ships code), mitigated by
  `--match-head-commit` (merges only what the human saw) and by GitHub's own rules (no `--admin`: the `human-merges`
  ruleset of D40 still applies).

### Option B: memory approve/reject only in v1; the rest later

- The app shows the pass and the board read-only; send back, merge and fire a ticket stay in Multica and GitHub.
- About 800 fewer production lines and four fewer reviews; the app's main actions are missing in v1.

### Option C: read-only v1

- No write path at all; the app is a dashboard.

### Recommendation

Option A, in the last stage of the split, so the reads land and are used first.

## Decision 5: how `fogond` reaches GitHub (the pass: PRs, CI status, gate verdicts; merge)

The gate verdicts (`.fogon/reviews/`) live in each project's home repo on GitHub, and CI status and merge are
GitHub's. D48 requires an emulator for every external integration.

### Option A (recommended): the human's `gh` CLI, through a new adapter crate `fogon-github`

- `gh pr view --json state,headRefOid,reviewDecision,statusCheckRollup,...`, `gh api
  repos/{o}/{r}/contents/{path}?ref=...`, `gh pr merge --merge --match-head-commit <sha>`, `gh auth status`. Run with
  `tokio::process`, as `fogon-docker` runs `docker`.
- New production dependencies: none (`tokio`'s `process` feature).
- Pros: Fogón never reads, stores or sends a GitHub token: it stays in `gh`'s own store, and every action is the
  human's own, with their GitHub permissions and rulesets. The `gh` stand-in in `fogon-agent-cli-emulator` already
  exists (`pr view`, `pr list`); it needs `pr view --json` fields, `pr merge`, `api` contents and `auth status` (D48).
- Cons: `gh` must be installed and signed in (onboarding checks it; without it the pass shows Multica's PR links
  only); a process per call (bounded per collector cycle); parsing `gh`'s JSON ties Fogón to its field names.

### Option B: GitHub REST API with `reqwest` and a token in the keychain

- Pros: no external program; precise control of requests.
- Cons: Fogón stores a second high-value secret (a GitHub token that can merge), needs a login flow for it, and a
  GitHub HTTP emulator would have to be built from scratch.

### Option C: a local clone of each home repo, read with `git`

- Pros: verdict files without GitHub's API.
- Cons: covers neither CI status nor merge; needs a fetch per refresh and a folder per project.

### Recommendation

Option A.

## Decision 6: keep issue titles from Multica

The board, the pass and activity show issues. `fogon-multica` today reads no title on purpose (its contract says
titles are ignored), so the app could show only keys like `FOGO-85`.

### Option A (recommended): read and keep titles, as untrusted text

- `fogon-multica` reads `title` and `created_at` from `listIssues`; the state keeps them (one migration, nullable
  columns). Every title is escaped (hidden and format characters as `<U+XXXX>`), cut to 200 characters, returned as
  JSON text only.
- Pros: a usable board; no new request (same list call).
- Cons: Fogón stores agent- and human-written text it did not keep before; the CISO reviews it in C2.

### Option B: keys only, with a link to Multica

- Nothing new stored; the board is hard to read.

### Decided

Option A, by Andrew (FOGO-85, 2026-12-07: "the rail and the pass show them"). The CISO reviews the change in C2.

## Decision 7: how the chat with the Chief of Staff travels (D57)

D57 makes the chat the app's primary view from v1. The human talks only to the Chief of Staff (D15). The CoS answers
with text and structured cards. Everything goes through the orchestrator adapter (D42).

What is known about Multica's native chat comes only from the platform docs the brigade has: one conversation per
agent, one agent turn per human message, a branch per conversation, chat wakeups. Its REST API, whether a turn keeps
the provider session, whether messages during a turn are coalesced, and its tokens per message could not be checked
(the Architect may not run `multica chat`; the run has no network). Sub-issue X0 checks them.

### Option A (recommended in revision 3; the fallback since D60): a per-project desk issue and its comments

- One issue per project, assigned to its Chief of Staff, marked `fogon_kind=desk` and hidden from the board. The
  human's message is a comment by the human; Multica wakes the assignee on a comment, as it wakes every brigade role
  today. The CoS answers with comments whose D16 header may carry a `card`.
- Cost: one Chief of Staff run per message (fewer if Multica coalesces comments during a run), counted by
  `fogon stats` like any run.
- Pros: every mechanism (wake on comment, authorship, threading) is already proven by the brigade; the adapter needs
  comments anyway (send back); the emulator needs one more read (list comments) and a scripted CoS.
- Cons: a long thread costs the CoS more to read (bounded by its `--since` reads); a desk issue is an issue that is
  not a ticket, filtered by metadata everywhere.
- New production dependencies: none.

### Option B: Multica's native chat

- Pros: the conversation may keep the provider session (cheaper per message, if X0 confirms); Multica's own UI shows
  it.
- Cons: unverified API; nothing in Fogón's contract or emulator; the CoS role works on issues today; the emulator
  needs a chat model built from scratch. Becomes the better choice only if X0 shows a large saving per message.

### Option C: fogond talks to a model itself

- Rejected: it bypasses the orchestrator (D27, D42) and the CoS's memory, tools and guard.

### Recommendation (revision 3)

Option A now, behind a `ChatPort` in `fogon-core`, so that switching to B after X0 changes the adapter, not the API.
Either option needs the Chief of Staff role to know the desk and the cards. That change is to `roles/` and the
workflow template, which D46 reserves to Andrew and his assistant (sub-issue X1).

### Evidence from X0 (FOGO-108) and the decision (D60)

FOGO-108 answered the open questions from Multica's source (`multica-ai/multica` at `e1fe10d66`, the 0.11.1 CLI):

- REST: `POST /api/chat/sessions {agent_id, title, project_id}`; `POST /api/chat/sessions/{id}/messages {content,
  attachment_ids, steer, submission_id}`; `GET .../messages` and `.../messages/page`; `GET .../pending-task`; normal
  member auth, the same model as issue comments.
- A chat turn resumes the provider session (`PriorSessionID`). Messages that arrive before a turn starts form one
  input batch; `steer` redirects the active turn.
- A message is text (`content`) plus `message_kind`, `quick_actions` and `failure_reason`; no typed card payload, so
  cards travel as the YAML header at the start of `content`, parsed by `fogon-core`, as with comments.
- Realtime events on Multica's WebSocket: `chat:message`, `chat:done`, `chat:quick_actions`, `chat:session_*`,
  `chat:wakeup_changed`. Token-by-token streaming of reply text is not verified.

Measured for the same 5 messages to the Chief of Staff (claude-sonnet-5-5): desk comments vs. native chat, cache-read
tokens 1,114,404 vs. 420,913 (−62 %), cache-write 38,586 vs. 22,898 (−41 %), output 5,401 vs. 2,807 (−48 %), replies
in 7–22 s vs. 4–18 s; about 55 % less cost per message, falling with each turn on the chat.

**Decided (D60): Option B, Multica's native chat.** One session per project, owned by the human, with that project's
CoS. The thread the app shows merges the session with the CoS's `to: [human]` comments on project issues, because a
CoS run on an issue cannot post into a chat session. Option A stays the documented fallback behind the same
`ChatPort`; it is not built in v1. Spec FOGO-85, "Chat with the Chief of Staff", has the details.

## Decision

Accepted by Andrew on 2026-12-07 (D58, D59):

1. **`axum` 0.8.9** with the features listed below (1A).
2. **Server-Sent Events read with `fetch`, with `Last-Event-ID` replay** (2A). Everything the app sends (chat
   messages, actions) goes up as `POST`; Chief of Staff replies, cards and kitchen events come down on the stream.
3. **Loopback, a per-start token in a user-only file, `Host` and `Origin` allow-lists** (3A), as designed.
4. **Every human write in v1** (4A), each its own sub-issue and CISO review. D59 adds one: "Always allow" from an
   approval card (Decision 8).
5. **GitHub through both the human's `gh` session and "Continue with GitHub"** (D59): 5A plus an OAuth device flow
   (Decision 9). The token of the device flow is kept in the system keychain (a CISO point).
6. **Issue titles** are kept (6A).
7. **The chat travels on Multica's native chat** (7B, D60; it replaces 7A, which was accepted with D58 and is now
   the fallback).
- **Dependencies approved:** `axum` 0.8.9; direct use of `tokio-stream` 0.1.19 and `getrandom` 0.4.3; `tokio`'s
  `process` feature; the new internal crate `fogon-github`. **License:** the `BSD-3-Clause` exception for `matchit`
  0.8.4 only (DevOps: FOGO-87).

## WebSocket, when interactive terminals arrive (D58)

WebSocket is not in v1. It is added through `axum`'s `ws` feature when the app gets interactive terminals
(`xterm.js`). The upgrade request goes through the same `Host` and `Origin` checks as every request. Its
authentication path is fixed now:

- **A one-time ticket from a `POST`.** The app calls `POST /v1/ws-tickets` (bearer token, JSON content type, so the
  usual checks and CORS preflight apply) with the target (for example a terminal id). The daemon answers a ticket: 32
  random bytes, hex, **single use, valid 30 seconds**, bound to that target and to the request's `Origin`. The app
  opens `ws://127.0.0.1:<port>/v1/<target>?ticket=<ticket>`. The daemon accepts the upgrade only when the ticket
  exists, is unexpired, unused, matches the target and the upgrade's `Origin`, and then deletes it.
- **Why not the token in `Sec-WebSocket-Protocol`:** the server must echo the selected subprotocol in its response,
  so the long-lived session token would be reflected in a response header and kept in every header log and
  developer tool for the daemon's whole life. A ticket is worthless after one use or 30 seconds, and it is bound to
  one target and one origin. It costs one `POST` per connection.
- Adding `ws` brings new crates (`tokio-tungstenite` and its tree): a dependency decision (D39) at that time.

## Decision 8: "Always allow" from an approval card (D59)

D59: when the guard refuses a command, the human sees a card; "Always allow for <station>" adds the rule to that
station's policy, effective from the next run, with no live pause of the agent.

- **Where the card comes from** (amended after the CISO's design review, finding F1: text alone can be forged, for
  example by `grep` over a file that holds a refusal line). `fogond` already reads run messages for "the line". It
  creates a card only when all three hold: (1) the whole error result of a `Bash` tool call is exactly the guard's
  line, anchored, with the station's own guard command, policy path and role; (2) the refused program or multica
  words appear as command words in the same tool call's `command`; (3) `fogond` re-runs the guard's evaluator
  (`fogon-claude-code`) on that command with the station's computed policy and it refuses with the same reason.
  The card is then generated by `fogond`, not written by an agent, and shown in the project's Chief of Staff thread
  (no other role speaks to the human, D15). A forged line fails (1), (2) or (3).
- **What can be allowed** (amended for finding F2). Only refusals of the allow-list kind: "command not allowed for
  this role: `<program>`" and "multica subcommand not allowed for this role: `<subcommand>`". Structural refusals
  (globs, command substitution, redirection, paths outside the workspace, reading credentials) are shown with no
  "Always allow". One source of truth in `fogon-core`: the guard's `FORBIDDEN_COMMANDS` and `INTERPRETERS` move
  there unchanged and the guard imports them; `HARD_DENY` adds every other shell or code runner (`awk`, `sed`, `lua`,
  `php`, `tclsh`, `expect`, `deno`, `bun`, `npx`, editors, `find`, `open`, `docker`, `crontab`, ...), network tools
  and machine or secret tools; multica words are allowed only from a fixed allow-list (issue and repo operations a
  role pack already grants); everything else is denied. Project code runners (`cargo`, `make`, `npm`, ...) are
  allowable but the card carries `runs_code: true` and a warning. `fogon permissions install` re-checks every
  `allow` entry against the same lists and refuses the whole install on any bad entry, so a hand-edited
  `factory.yaml` cannot bypass them. The rule is computed by `fogond` from the refusal (the exact program or
  subcommand), never taken from the request or from agent text. Full lists: spec FOGO-85, "Approval cards".
- **Write path (the same install path).** The rule is added to the station in `factory.yaml` (a new optional
  `agents[].allow` list of `{command}` or `{multica}` entries). `fogon permissions install` reads it, together with
  the role pack and `--stack-commands`, and generates the station's `policy.json` and `settings.json`, as it does
  today. `fogond` runs as the human and never runs `sudo` (D32); the policy files belong to the agents' user. So the
  rule is in force from the agents' next run **after `fogon permissions install` runs as the agents' user**. The card
  shows that exact command for the human to run. Making the reinstall automatic needs a privileged helper; that is
  out of v1, and the CISO and Andrew should weigh it (spec, "Approval cards").
- New production dependencies: none.

## Decision 9: "Continue with GitHub" through the OAuth device flow (D59)

- `fogon-github` gets a second backend next to the `gh` CLI: GitHub's REST API with a user token, through `reqwest`
  and `rustls` (already workspace dependencies through `fogon-multica`, ADR 0002). **No new crate.**
- Sign-in is GitHub's OAuth **device flow**: `fogond` asks GitHub for a device code with the app's public client id,
  the app shows the user code and GitHub's verification URL, and `fogond` polls for the token at GitHub's interval.
  No client secret exists anywhere (the device flow does not use one). The client id is public: compiled into
  `fogond`, with a `github.client_id` override in `factory.yaml` for tests and forks. Andrew registers the OAuth app
  under `fogondev` when the implementing part needs the id.
- Scope: `repo` (private repositories' contents and merge). The token is stored in the system keychain through
  `fogon-keyring`, under the Fogón-specific service `dev.fogon.github` and the issuing API host, never in a file or a
  response, and sent only to the host it was issued for (CISO N6). A GitHub App with per-repository installs is the
  narrower option for later.
- The human picks the method once: `gh` session or GitHub sign-in. Every GitHub operation of the pass and merge
  goes through the `Forge` port, whichever backend is active.
- D48: GitHub's REST API and device flow need an HTTP emulator (`fogon-github-emulator`, a dev tool, never shipped).

## Decision 10: how `fogond` learns of new chat messages (D60) — Status: accepted (option A, D61)

D60 asks for Multica's realtime WebSocket chat events, re-emitted on fogond's SSE stream, with polling as the
fallback. Fogón has no WebSocket client: `reqwest` 0.13 (the workspace's HTTP client) does not speak WebSocket, and
`axum`'s `ws` feature is server-side and not enabled. So a WebSocket client is a new production dependency (D39), and
the human decides. Polling is built in every option, because it is the fallback; the app sees the same
`chat.message` and `chat.cos_state` events whichever option runs.

What is not known yet: how a client authenticates and subscribes on Multica's realtime WebSocket (FOGO-108 lists the
event names from `pkg/protocol/events.go`, not the handshake), and the exact dependency tree. **This run could not
resolve the tree:** the agent has no network, and `cargo add --offline` finds no `tokio-tungstenite` in the local
registry cache. Before B is built, a run with network resolves it in a scratch copy (`cargo add`, `cargo tree`,
`cargo deny check licenses`, never building) and records it here.

### Option A (recommended for v1): polling only; the WebSocket later, if measured need

- While a session's CoS is `thinking`, or for 60 seconds after a human send, fogond polls `pending-task` and the newest
  message page every 2 seconds; otherwise once per collector cycle (default 15 s).
- Latency: a reply shows up at most 2 seconds after its turn ends, on turns that take 4–18 seconds (FOGO-108). Replies
  are whole per turn (`chat:done`), so the WebSocket would not show partial text either.
- Load: about 1 request per second per active conversation, only while it is active.
- Pros: no new dependency and no new protocol code; one code path (the fallback is the main path); the emulator
  needs no WebSocket.
- Cons: up to 2 seconds of extra latency; a burst of requests during a turn; `chat:wakeup_changed` and session
  changes are seen at the next cycle.
- New production dependencies: none.

### Option B: a WebSocket client now (`tokio-tungstenite`, rustls)

- `fogon-multica` keeps one connection per workspace, authenticated with the Multica token (never in a URL),
  subscribed to the chat events of the stored sessions; drops fall back to polling with backoff 1 s → 60 s and a
  catch-up read (spec part CH3, AC58b, AC58c).
- Pros: replies appear about at once; fewer requests; what D60 described.
- Cons: a new direct production dependency and its tree (typically `tungstenite`, `sha1`, `data-encoding`,
  `httparse`, `http`, `utf-8`, `rand`; exact versions, features and licenses **unresolved**, see above); Multica's
  WebSocket handshake must be verified first; the emulator needs a WebSocket server; two code paths to test.
- New production dependencies: `tokio-tungstenite` (exact version and features to be resolved) as a direct
  dependency of `fogon-multica`.

### Option C: a minimal WebSocket client written on `hyper` 1 (already in the tree through `reqwest`)

- Rejected: frame parsing, masking and the handshake written by hand are security-sensitive protocol code for a gain
  of seconds; the handshake check needs SHA-1 anyway (a new crate).

### Recommendation

Option A for v1: every acceptance criterion of the chat holds with it, it adds nothing to the tree, and replies are
whole per turn. Add B as part CH3 when the human wants instant replies or the polling load shows up, after its tree
is resolved and approved. If the human picks B now, CH3 is created and stays blocked until its tree is resolved and
the license check is clean.

### Decided (D61)

**Option A: polling only in v1**, by Andrew on 2026-12-07 (relayed on FOGO-85). No WebSocket dependency now. A
WebSocket client can be added later behind the same `ChatPort`, as its own ADR revision: a D39 decision with the tree
resolved, Multica's handshake verified, and the CH3 acceptance criteria kept in the spec as the starting point. No new
production dependency comes from this decision.

## Consequences

- `fogon-daemon` gets these direct production dependencies, exact versions and features:
  - `axum = { version = "0.8.9", default-features = false, features = ["http1", "tokio", "json", "query"] }` (new)
  - `tokio-stream = { version = "0.1.19", default-features = false, features = ["sync"] }` (already in the tree)
  - `getrandom = "0.4.3"` (already in the tree)
  - `tokio` (workspace) with features `rt-multi-thread`, `net`, `sync`, `time`, `signal`, `macros`, `process`
  - existing workspace crates: `serde`, `serde_json`, `thiserror`, `fogon-core` and the adapters it wires
    (`fogon-yaml`, `fogon-multica`, `fogon-sqlite`, `fogon-keyring`, `fogon-markdown-memory`,
    `fogon-host-runtime`, and the new `fogon-github`).
  - The Developer adds them to `[workspace.dependencies]` with a comment naming this ADR, as the other entries do.
- New adapter crate `fogon-github` (depends on `fogon-core`, `tokio` with `process`, and the workspace's `reqwest`,
  `rustls`, `serde` and `serde_json` for the device-flow backend); no new external crate. New dev crate
  `fogon-github-emulator` (D48).
- `factory.yaml` gains an optional `agents[].allow` list and an optional `github` section (`client_id`, `api_url`).
  Writes to `factory.yaml` from `fogond` parse it, change the draft, render it with `render_factory`, check the result
  parses, keep the previous file as a timestamped backup and replace it atomically. Comments in the file are not
  kept: the renderer writes the canonical form.
- `multica.yaml` gains, each with the part that first uses it (minor bumps): `title` and `created_at` on
  `IssueSummary`, run messages, linked PRs, add a comment, change a status, create an issue; the emulator gains the
  same. The `gh` stand-in gains `pr view --json` fields, `pr merge`, `api` contents and `auth status`.
- The human's writes go out with the human's identities; agents (another macOS user, D32) cannot reach them.
- `deny.toml` needs `{ allow = ["BSD-3-Clause"], crate = "matchit" }` before the first part merges: FOGO-87.
- `axum` is pinned; an upgrade to 0.9 is its own change with a CISO look at the middleware.
- The event stream is one-way; terminals add WebSocket with the ticket path above.
- Chief of Staff replies arrive whole, one per chat turn. A `chat.partial` event is added (a minor contract version)
  only if Multica's chat is shown to stream reply text.
- Server mode (binding beyond loopback, TLS, remote clients, the concept's "existing `fogond`" onboarding choice)
  needs a new ADR; nothing in v1 prepares it beyond the allow-lists being configurable.
- The chat (D60) adds Multica's chat sessions, message pages, sends with `steer` and `submission_id`, the pending task
  and the comment list since an anchor to `fogon-multica` and `multica.yaml`; `chat_sessions`, `chat_issue_notes`
  and `chat_answers` to the state; and to the emulator chat sessions, one task per input batch, `steer`,
  `submission_id` de-duplication, the pending task and a scripted Chief of Staff. New chat messages are found by
  polling (Decision 10, D61); no WebSocket client and no new dependency in v1. FOGO-109 (the CoS role learns the chat and its wakeups, D46) is the human's.
- Live pauses of an agent and editing the brigade are out of v1 (D59); they need their own ADR and CISO review.
