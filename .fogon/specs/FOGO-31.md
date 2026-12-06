# FOGO-31: Multica emulator for end-to-end verification (D48)

Status: ready for design review (revision 2, after the CISO's round 1 `.fogon/reviews/FOGO-31-design.md`: F1 fixed,
N1–N6 taken; see "Changes in revision 2" at the end).
Contracts: `.fogon/contracts/multica.yaml` version **1.1.0** (unchanged: the emulator serves it) and the new
`.fogon/contracts/multica-emulator.yaml` version **1.0.0** (the seed file and the two `/_emulator/` inspection
endpoints, which only the emulator has).
Depends on: FOGO-22 (sync, adopt), FOGO-15 (doctor), FOGO-26 (done).
New production dependencies: none (see "Dependencies"). No ADR is needed: every decision below is reversible and uses
only the accepted stack and crates already approved (ADR 0002: `serde`, `serde_json`; `clap` from FOGO-15).
Quality gate changes: one optional architecture rule, proposed through the Chief of Staff (see "Requests to the Chief
of Staff"). Infrastructure sub-issue: only if the human accepts that rule.

## Problem

Every `fogon` command that talks to Multica is verified today against simulations that live inside the tests:
`crates/fogon-cli/tests/sync.rs` has a stateful `Sim`, `crates/fogon-cli/tests/doctor.rs` and
`crates/fogon-multica/tests/` use canned answers from `crates/fogon-multica/tests/support/mod.rs`. Nobody can start one
of them and run `fogon` by hand, so a change to a command cannot be shown working end to end without the human's real
Multica (which the brigade must never touch). D48: verification is key for autonomous development.

## Scope

- A new workspace crate `fogon-multica-emulator` (library + binary `fogon-multica-emulator`): a standalone, stateful,
  in-memory Multica that serves every endpoint of `.fogon/contracts/multica.yaml` 1.1.0, seeded from a JSON file.
- Strict behavior: requests outside the contract fail loudly (status code **and** a stderr line); request bodies are
  validated against the contract's write schemas.
- Two inspection endpoints under `/_emulator/` (state and request log) for demos and tests.
- An example seed with a hand-made brigade, the matching `factory.yaml` (emulator-only variables, decision 7) and a
  committed demo script, used by the end-to-end test and by the `## Demo` sections of pull requests.
- One end-to-end test that runs the real `fogon` binary through `doctor`, `adopt`, `sync`, `sync --apply`, `sync`.
- The stateful `Sim` in `crates/fogon-cli/tests/sync.rs` is replaced by the emulator; the healthy-Multica cases of
  `crates/fogon-cli/tests/doctor.rs` use it where that is simpler.
- A proposal for where the D48 `## Demo` rule lives (sent to the Chief of Staff; changing roles or workflow is the
  human's decision).

## Non-goals

- Issues, comments, tasks, runs, daemons, the WebSocket API, authentication flows (login, PAT creation), pagination,
  `include_archived`, `status_mapping`, `dry_run`: nothing `fogon` does not call. Because the emulator has no issues,
  the "a status still used by issues" 4xx of `updateWorkflow` / `setProjectWorkflow` never happens in it; those error
  paths stay covered by the canned server.
- Fault injection (delays, chunked bodies, oversized or malformed answers, arbitrary status codes). That stays in
  `crates/fogon-multica/tests/support/mod.rs`, which is an HTTP fault server, not a Multica simulation. The canned
  fixtures in `crates/fogon-multica/tests/sync.rs` (`simulation()`) also stay: they feed off-contract shapes on
  purpose (archived rows in listings, unknown handler types) to test the adapter's tolerance.
- Persistence: state lives in memory and is lost when the process ends. No `--save`.
- TLS, binding to anything but loopback, multiple accounts or tokens, several stateful workspaces.
- Shipping it: it is a dev/test tool. It is never a normal dependency of a shipped crate (see AC 20) and never part of
  a release artifact.
- Changing the `fogon` commands or the adapter. If the end-to-end test finds a bug in a command, the Developer reports
  it to the Chief of Staff as a new issue; it is not fixed in these pull requests.

## Decisions taken in this spec (reversible, no new technology)

### 1. Where it lives: its own crate, library plus binary

- `crates/fogon-multica-emulator` (the `crates/*` glob already makes it a member; the name follows the `fogon-*`
  rule). `src/lib.rs` exposes the emulator so tests start it in process; `src/main.rs` is a thin binary.
- It depends on no workspace crate: it does not reuse `fogon-multica`'s types, so a bug in the adapter cannot hide by
  being copied into the emulator. It implements the contract independently.
- Other crates use it only as a **dev-dependency** (`fogon-cli` for the end-to-end and migrated tests).
- Why not a binary inside `fogon-cli` or behind a feature flag: it would ship with `fogon`. Why not a test helper
  module: the issue asks for something a person can start.

### 2. HTTP with the standard library, as the test server does today

- `std::net::TcpListener` on `127.0.0.1` only, one thread per connection, HTTP/1.1, `Connection: close`, responses
  with `Content-Length`. Requests with `Transfer-Encoding` are refused (see "HTTP layer"); the adapter never sends
  them.
- No async runtime and no HTTP server crate: the existing `support::Server` proves 200 lines are enough, and a new
  server crate would be a production dependency for the human to approve (D39) for no gain at this scale.
- Trade-off: no keep-alive and no pipelining. `fogon` opens one connection per request (it works today against the
  same kind of server), so nothing is lost.

### 3. One stateful workspace, seeded from JSON

- The seed is a JSON file (schema `Seed` in `.fogon/contracts/multica-emulator.yaml`). JSON, not YAML: the YAML
  library is limited to `fogon-yaml` by ADR 0003, and `serde_json` is already approved.
- The emulator holds one stateful workspace (the one `fogon` is configured for) plus a read-only list of other
  workspaces the account belongs to (so `doctor` can be shown failing on a wrong slug).
- Entities are stored as JSON objects exactly as seeded or created, so fields the contract does not list (`model`,
  `custom_env`, `extra`) survive every read and write, as in the real Multica.

### 4. Deterministic IDs and clock

- New IDs are `00000000-0000-4000-8000-<12 lowercase hex>` from a counter starting at `0x0000000f0000`, skipping any
  ID already present in the state. Valid UUIDs (the adapter refuses anything else) and stable across runs, so the
  output of a demo is reproducible.
- `archived_at` takes the seed's `clock` value (default `2026-01-01T00:00:00Z`). No clock reading, no time crate.

### 5. Strictness: loud, never silent

Every response with status 400 or above is also written to stderr as one line:
`emulator: <status> <METHOD> <path>: <reason>` (the reason never contains a header value or a request body). The
method and path come from the client, so before they are written anywhere (stderr, `unexpected`, the request log,
an error body) every character outside printable ASCII (`0x20`–`0x7e`) and every backslash is escaped as `\xNN` per
byte; a client cannot forge a line or a terminal sequence. In addition the emulator classifies the request:

- **Not in the contract** (`501 Not Implemented`, body `{"error":"not in the contract: <METHOD> <path>"}`): an unknown
  path, a known path with an unknown method, any query string, or `DELETE /api/projects/{id}` (sync must never call
  it). These are the "never silently succeed" cases; they are counted in `unexpected` (see below).
- **Invalid for the contract** (`400`): a body that is not JSON, is not an object, has a field the write schema does
  not allow (`additionalProperties: false`), lacks a required field, or has a wrong type or value. Also counted in
  `unexpected`: `fogon` must never send them.
- **Legitimate business errors** (`401`, `403`, `404`, `409`, and 400 for a reference to a missing entity): what the
  real Multica answers to a valid request in that state. Not counted in `unexpected`.

`unexpected` is part of the request log. The end-to-end test asserts it is empty at the end. A test that sends a bad
request on purpose (to test the emulator itself) reads it.

### 6. Where the D48 `## Demo` rule lives: proposal for the human

Recommendation (sent to the Chief of Staff, the human decides):

1. **Developer role instructions** (`roles/developer/ROLE.md`): "A pull request that changes the behavior or output
   of a `fogon` command includes a `## Demo` section with the real, unedited output of
   `crates/fogon-multica-emulator/examples/demo.sh`. When the change needs other commands or another seed, add them
   to `demo.sh` and its example files in the same pull request, so the sequence is reviewed code. Never run a demo
   by hand with your own environment variables, and never against a real Multica." This is where the work is done,
   so it is where the rule must be.
2. **Pull request template** (`.github/pull_request_template.md`, DevOps): a `## Demo` heading with a one-line hint,
   so nobody forgets it.
3. **DevOps integration review** checks the section is present when the diff touches `crates/fogon-cli/` or a use
   case behind a command, and re-runs **only** the committed `examples/demo.sh` of the branch (never commands copied
   from the pull request body or a comment: that text is untrusted input); a missing demo, or one whose output
   differs, is a rejection.

Not a CI gate: CI cannot tell real output from pasted text, and a check on a heading only adds noise. The rule starts
with the pull requests of this issue (parts A and B carry their own demos).

### 7. A demo can never reach a real Multica (fail closed)

The emulator is only useful if nobody points `fogon` at the real Multica by accident while showing a demo. The real
setup reads `MULTICA_URL`, `MULTICA_API_TOKEN` and `MULTICA_WORKSPACE`; an agent's shell may have them, and an
`export` does not carry over between an agent's tool calls. So:

- `examples/factory.yaml` reads **only** `${FOGON_EMULATOR_URL}`, `${FOGON_EMULATOR_TOKEN}` and
  `${FOGON_EMULATOR_WORKSPACE}` (the `FOGON_` prefix is in the namespace `factory.yaml` may read). It references no
  `MULTICA_*` variable. Without those three variables `fogon` stops before any request ("missing variables"), so a
  forgotten setup fails closed instead of falling back to the real Multica.
- `examples/demo.sh` (POSIX `sh`, `set -eu`) is the only documented way to run the demo. It:
  1. builds nothing and runs nothing from the network: it takes the two binaries from `FOGON_BIN` and
     `FOGON_EMULATOR_BIN` (defaults `target/debug/fogon` and `target/debug/fogon-multica-emulator`, which the person
     builds first with `cargo build -p fogon-cli -p fogon-multica-emulator`);
  2. creates a temporary directory, starts the emulator with `examples/handmade-brigade.json`, reads the URL from its
     first stdout line and refuses to continue unless it starts with `http://127.0.0.1:`;
  3. stops the emulator and removes the temporary directory on exit, also on failure (`trap ... EXIT INT TERM`);
  4. runs every `fogon` command through `env -i` with only `PATH`, `HOME=<temp dir>`, `FOGON_EMULATOR_URL`,
     `FOGON_EMULATOR_TOKEN` and `FOGON_EMULATOR_WORKSPACE`, and always with `--config examples/factory.yaml` and
     `--state <temp dir>/state.db`. No `MULTICA_*` variable, no `FOGON_STATE_PATH`, no real `~/.fogon/state.db`
     reaches a command, whatever the caller's environment holds;
  5. prints each command (`$ fogon ...`, with the token variable shown by name, never its value) before its output,
     so the transcript is ready to paste into `## Demo`;
  6. runs the standard sequence: `doctor`, the five `adopt agent`, `adopt project fogon`, `sync`, `sync --apply
     <fingerprint>` (read from the previous output), `sync`.
- The token in the seed and the script is the placeholder `mul_placeholder_token`.

## Behavior

### Binary

```
fogon-multica-emulator --seed <PATH> [--port <N>]
```

- `--seed` is required. `--port` defaults to `0` (a free port). The binary always binds `127.0.0.1`; there is no
  option to bind another address.
- On success it prints exactly one line to stdout, `listening on http://127.0.0.1:<port>`, flushes it, and serves
  until it is killed. Scripts read that line to get the URL.
- A seed it cannot read or that is invalid: exit code 2, one line per problem on stderr naming the JSON path
  (`seed: agents[2].id: not a UUID`), nothing on stdout, no port opened. The value of `token` is never printed.
- A port it cannot bind: exit code 1, one stderr line.
- `--help` documents the seed format by pointing to the example seed and the contract.

### Library (`fogon_multica_emulator`)

- `Seed::from_json(&str) -> Result<Seed, SeedErrors>` and `Seed::from_file(&Path)` (same validation as the binary).
- `Emulator::start(seed) -> io::Result<Emulator>` binds `127.0.0.1:0` and serves on background threads.
- `Emulator::url() -> &str`, `Emulator::state() -> serde_json::Value` (same body as `GET /_emulator/state`),
  `Emulator::log() -> serde_json::Value` (same body as `GET /_emulator/log`).
- `Emulator::with_state(|state| ...)` lets a test change the state between two commands (the "a project appears
  between plan and apply" test). The closure gets the same JSON shape as `state()`; the emulator re-validates it as a
  seed afterwards and panics in the test if it is invalid (test-only convenience; the binary has no equivalent).
- Every public item has a doc comment.

### Seed (`Seed` in `multica-emulator.yaml`)

```json
{
  "token": "mul_placeholder_token",
  "server_version": "0.11.1",
  "clock": "2026-01-01T00:00:00Z",
  "workspace": {"id": "<uuid>", "name": "Fogón dev", "slug": "fogondev", "role": "owner", "repos": []},
  "other_workspaces": [{"id": "<uuid>", "name": "Other", "slug": "other"}],
  "statuses": [{"key": "todo", "name": "Todo", "category": "unstarted"}],
  "runtimes": [], "agents": [], "workflows": [], "projects": [],
  "resources": {"<project uuid>": []}
}
```

Validation (all problems reported, not only the first):

- `token`: required, 1–256 visible ASCII characters (`0x21`–`0x7e`). Tests and examples use a placeholder.
- `server_version`: optional string; when absent, `GET /api/config` omits it (a development build of Multica).
- `workspace.id` a UUID, `workspace.slug` non-empty, `workspace.role` one of `owner`, `admin`, `member` (default
  `owner`). `workspace.repos` entries are objects with a string `url`.
- `statuses`: required; keys match `^[a-z][a-z0-9_]*$`, unique; it must contain `todo`, `done` and `cancelled` (the
  statuses Multica adds to every workflow).
- Every entity has a UUID `id`, unique across the whole seed. Entities follow the read schemas of `multica.yaml`
  (`Runtime`, `Agent`, `Workflow`, `Project`, `ProjectResource`) for the fields listed there; other fields are kept
  as they are.
- References resolve: `agents[].runtime_id` to a runtime, workflow step handlers of type `agent` to an agent,
  `steps[].status_key` to a status, `projects[].workflow_id` (when not null) to a workflow, `resources` keys to
  projects. `workflows[].project_ids` must equal the set of projects bound to it (the emulator keeps it derived).

### Authentication and workspace header

- `GET /api/config` and nothing else is public.
- Every other request needs `Authorization: Bearer <token>` with exactly the seed token; otherwise `401`
  `{"error":"unauthorized"}`. The `/_emulator/` endpoints need it too.
- `GET /api/workspaces` ignores `X-Workspace-Slug` and lists the stateful workspace (with its `repos`) and the other
  workspaces (without state; `repos` empty).
- Every other `/api/` endpoint needs `X-Workspace-Slug`: missing → `400`; a slug that is not the stateful
  workspace's → `403` `{"error":"not a member of this workspace"}` (also for the slug of an "other" workspace: they
  have no state to serve).

### Endpoints (state changes; responses follow the read schemas)

Unless said otherwise, a write returns the full updated entity, creates answer `201`, the rest `200`, an ID path that
matches nothing answers `404`. "Validate" means the write schema of `multica.yaml` (decision 5).

| Operation | Behavior |
| --- | --- |
| `getConfig` | `{"server_version": ...}` (omitted when the seed has none). |
| `listWorkspaces` | See above. |
| `updateWorkspaceRepos` | `id` must be the stateful workspace (`404` otherwise); role `member` → `403`. Validate. Each URL is trimmed; a URL that is not `http://`, `https://`, `ssh://` or `user@host:path` → `400`; duplicates (after trimming) keep the first. Entries are stored as received (all fields, same order) with the trimmed `url`. |
| `listIssueStatuses` | `{"statuses": [...]}` in catalog order. |
| `createIssueStatus` | Validate. Existing key → `409`. Appended; returns it. |
| `listRuntimes` | The seeded runtimes. |
| `listAgents` | Agents without a non-null `archived_at`, in creation order. |
| `createAgent` | Validate (all six fields, `visibility: workspace`, `max_concurrent_tasks: 1`). Unknown `runtime_id` → `400`. A non-archived agent with the same `name` → `409`. Stored with a new `id`, `archived_at: null`, `custom_env: {}`. |
| `updateAgent` | Validate (`minProperties: 1`; `custom_env` or any other field → `400`). Unknown runtime → `400`; renaming to a name another non-archived agent has → `409`. Merges the sent fields. Archived agents can be updated. |
| `archiveAgent` | Sets `archived_at` to the clock (kept when already archived). |
| `listWorkflows` | `{"workflows": [...]}`, each with its derived `project_ids`. |
| `createWorkflow` | Validate. Every `status_key` in the catalog, every `agent` handler pointing to an agent that is not archived, each `status_key` at most once, `next_status_key` / `back_status_key` (when present) in the catalog; otherwise `400`. Missing `todo` is inserted first, missing `done` and `cancelled` appended, all with handler `none`. Stored with `is_default: false`, `project_ids: []`. Steps are stored as sent, with `instructions: ""` when omitted. |
| `updateWorkflow` | Same validation and completion; replaces `name`, `description` and `steps`. |
| `listProjects` | `{"projects": [...]}` without archived ones. |
| `createProject` | Validate. Unknown `workflow_id` → `400`. Stored with a new `id`, `archived_at: null`; each resource gets a new `id`, in order. |
| `updateProjectTitle` | Validate. Replaces `title`. |
| `archiveProject` | Sets `archived_at` (kept when already archived). Its workflow binding and resources stay. |
| `setProjectWorkflow` | Validate. Unknown workflow → `400`. Rebinds (the old and new workflows' `project_ids` follow). |
| `listProjectResources` | `{"resources": [...]}` of the project (any `resource_type`). |
| `addProjectRepo` | Validate. A `github_repo` with the same `url` on the project → `409`. Appended with a new `id`. |
| `removeProjectResource` | Removes it; unknown resource on the project → `404`. Answers `200` with `{}`. |

### Inspection endpoints (`multica-emulator.yaml`)

- `GET /_emulator/state`: the whole state in the seed format, with `token` replaced by `"<redacted>"`. The output
  can be saved and used as a seed after putting a token back.
- `GET /_emulator/log`: `{"requests": [...], "unexpected": [...]}`. Each request: `method`, `path`, `status`, `body`
  (the request body as a string, or `""`). Headers are not recorded. `unexpected` lists `"<status> <METHOD> <path>:
  <reason>"` for every 501 and every contract-invalid 400 (decision 5). The inspection requests themselves are not
  logged.

### HTTP layer

- Request head over 64 KiB → `431`; body over 8 MiB → `413`; a `Content-Length` that is not a number, or any
  `Transfer-Encoding` → `400`. A client that stops sending for 10 seconds is dropped.
- At most 64 connections are served at once; a connection over that cap gets `503` `{"error":"busy"}` (written
  from the accept loop, without reading the request) and is closed. `fogon` never has more than one open.
- Responses: `Content-Type: application/json` and `Content-Length`; error bodies are `{"error": "<reason>"}`.
- A panic in one request's handler never stops the server or poisons the state for later requests (the lock is
  recovered; that request gets `500`).

### Example seed and demo (`crates/fogon-multica-emulator/examples/`)

- `handmade-brigade.json`: workspace `fogondev`, the default status catalog plus the six brigade statuses, one online
  local runtime `Claude (m1)` with a daemon ID, the five brigade agents created by hand (names such as `Hand
  architect`, `model` and a placeholder `custom_env` set), one workflow `Fogón brigade (fogon)` bound to project
  `fogon`, its two `github_repo` resources, and the registry with the project repos and the memory repo. Placeholder
  token only.
- `factory.yaml`: the brigade matching that seed, reading only `${FOGON_EMULATOR_URL}`, `${FOGON_EMULATOR_TOKEN}` and
  `${FOGON_EMULATOR_WORKSPACE}` (decision 7). No `MULTICA_*` variable.
- `demo.sh`: the committed demo (decision 7).
- `README.md` in the crate: how to start the emulator by hand for exploration, and that demos are run only with:

```sh
cargo build -p fogon-cli -p fogon-multica-emulator
crates/fogon-multica-emulator/examples/demo.sh
```

  The README shows no `export` of `MULTICA_*` variables and no `fogon` command without `--config` pointing to the
  example and `--state` pointing to a temporary path.

## Acceptance criteria

Emulator, through its binary or its library:

1. `fogon-multica-emulator --seed <valid>` prints exactly `listening on http://127.0.0.1:<port>` as its first stdout
   line, and the port answers `GET /api/config` with the seed's `server_version`.
2. The listening socket is bound to `127.0.0.1` (checked from the URL and by the socket's local address in the
   library); the binary has no option that changes the address.
3. An invalid seed (a non-UUID ID, a duplicate ID, a dangling `runtime_id`, a missing `todo` status, a token with a
   space) exits with code 2, prints one stderr line per problem with its JSON path, prints nothing on stdout, and no
   stderr line contains the seed token.
4. Without the token, or with another one, every endpoint but `GET /api/config` answers `401`; with it,
   `GET /api/workspaces` lists the stateful workspace with its repos and the other workspaces.
5. A missing `X-Workspace-Slug` answers `400` and a slug other than the stateful workspace's answers `403` on every
   workspace-scoped endpoint.
6. A path outside both contracts, a known path with another method, a request with a query string and
   `DELETE /api/projects/{id}` answer `501`, print one stderr line, and appear in `unexpected`.
7. For each write operation, a body with an extra field, a missing required field or a wrong type answers `400`,
   changes nothing in `GET /_emulator/state`, and appears in `unexpected`; `updateAgent` with `custom_env` is one of
   these cases.
8. Every write in the endpoint table changes the state as described there, checked through the listing endpoints:
   created entities appear with fresh UUID IDs, archived agents and projects disappear from their listings, a project
   rebound to another workflow moves between the two workflows' `project_ids`, removed resources disappear.
9. Fields the contract does not list survive: a seeded agent's `model` and `custom_env` and a registry entry's extra
   fields are unchanged after `updateAgent`, `updateWorkspaceRepos` keeping the entry, and a restart from the saved
   `GET /_emulator/state` (with the token put back).
10. The business errors of the endpoint table answer as stated (`409` duplicate status key, duplicate agent name,
    duplicate project repo; `400` unknown runtime, workflow, status key or agent handler; `403` registry change by a
    `member`; `404` unknown ID) and are **not** listed in `unexpected`.
11. `createWorkflow` without `todo`, `done` or `cancelled` steps returns and stores them added (todo first, the other
    two last, handler `none`).
12. Two emulators started from the same seed and given the same requests produce the same IDs and the same
    `GET /_emulator/state`.
13. `GET /_emulator/state` and `GET /_emulator/log` never contain the token or any `Authorization` value, also after
    a request that sent a wrong token.
14. A 9 MiB body answers `413`, a 70 KiB head answers `431`, a `Transfer-Encoding` request answers `400`, and the
    server still answers the next request.
14a. A request whose path holds a newline (`%0a` decoded or a raw `\n` in the request line), an ESC byte or a
    non-ASCII byte produces exactly one stderr line, and that line, the `unexpected` entry and the logged `path`
    contain the `\xNN` escapes and no raw control or non-ASCII byte.
14b. With 64 connections held open, the 65th gets `503` and is closed; once one is released, a new request is served.

End to end (`crates/fogon-cli/tests/e2e.rs`, the real `fogon` binary, the emulator from the example seed and
`examples/factory.yaml`). Every `fogon` child is started with `env_clear()` and only `PATH`, `HOME` (a temporary
directory) and the three `FOGON_EMULATOR_*` variables, and always with `--state` in a temporary directory:

15. `fogon doctor` exits 0 and prints the emulator's host and `version 0.11.1`.
16. `fogon adopt agent <role> <id>` for the five agents and `fogon adopt project fogon <id>` exit 0, and the log
    shows no request other than `GET`.
17. `fogon sync` exits 0, prints a plan with updates and no creates or deletes, and a fingerprint; no write request.
18. `fogon sync --apply <fingerprint>` exits 0; afterwards the emulator's agents carry the pack's instructions, keep
    their `model` and `custom_env`, and the workflow carries the rendered steps.
19. A second `fogon sync` exits 0 and prints `No changes. Multica matches factory.yaml.`; `unexpected` is empty after
    the whole run, and no stdout or stderr of any step contains the token.

Repository:

20. `fogon-multica-emulator` appears only under `[dev-dependencies]` of other crates (checked in review, and by the
    architecture rule if the human accepts it); `cargo tree -e normal -p fogon-cli` does not list it.
21. `crates/fogon-cli/tests/sync.rs` has no `Sim` and no other stateful simulation: its stateful tests run against
    the emulator, with the same assertions as today (AC numbers of FOGO-22 kept in the test names). No other test file
    defines a stateful Multica simulation.
22. `make check` is green, including coverage of at least 80% of lines for the new crate.
23. `examples/factory.yaml` references no `MULTICA_*` variable (a test reads the file and asserts it), and
    `fogon doctor --config examples/factory.yaml` run with `MULTICA_URL`, `MULTICA_API_TOKEN` and
    `MULTICA_WORKSPACE` set (to a local listener that counts connections) but no `FOGON_EMULATOR_*` variable exits 1
    naming the three missing variables, and the listener receives no connection.
24. `examples/demo.sh`, run by a test in `fogon-cli` with `FOGON_BIN` and `FOGON_EMULATOR_BIN` (the emulator binary
    next to the `fogon` test binary) and a hostile environment (`MULTICA_URL` pointing to a counting listener,
    `MULTICA_API_TOKEN` set to a sentinel, `FOGON_STATE_PATH` pointing to a file path in a temporary directory):
    exits 0; its stdout shows each command before its output and ends with `No changes. Multica matches
    factory.yaml.`; the listener receives no connection; the sentinel is in no output; the `FOGON_STATE_PATH` file is
    not created; after it exits the emulator's port refuses connections and the script's temporary directory is gone.
25. `crates/fogon-multica-emulator/Cargo.toml` has `publish = false` (directly or through `publish.workspace = true`
    with the workspace value `false`), checked with `cargo metadata` in a test or in review.

## Error cases

| Case | Result |
| --- | --- |
| Seed file missing, unreadable, not JSON or invalid | Exit 2, one stderr line per problem, no port opened |
| Port already in use | Exit 1, one stderr line |
| Wrong or missing token | `401`, stderr line |
| Missing / foreign workspace slug | `400` / `403`, stderr line |
| Request outside the contract | `501`, stderr line, `unexpected` |
| Body invalid for the contract | `400`, stderr line, `unexpected`, state unchanged |
| Reference to a missing entity, duplicate | `400` / `409`, stderr line, state unchanged |
| Unknown ID in the path | `404`, stderr line |
| Oversized head or body, `Transfer-Encoding` | `431` / `413` / `400`, connection closed |
| Handler panic | `500` for that request, server keeps serving |

## Security

- **Inputs**: the seed file (trusted: written by the person or test that starts the emulator, but validated); HTTP
  requests from any local process (untrusted).
- **Trust boundary**: loopback only. Any local user can reach the port while it runs; the token check is there to
  behave like Multica, not as protection. The emulator holds no real data and never contacts the network.
- **Secrets**: none real. The seed token is a placeholder by convention; it is still treated as a secret so the
  habit is right: never printed, never in the log, the state dump or an error line. Examples and tests use
  `mul_placeholder_token` (not a real token's shape beyond the prefix).
- **Resource limits**: head 64 KiB, body 8 MiB, 10 s read timeout, at most 64 concurrent connections (then `503`).
- **Log injection**: client-controlled method and path are escaped before they reach stderr, the log or an error
  body (decision 5, AC 14a).
- **No filesystem writes, no process spawning** in the emulator, `#![forbid(unsafe_code)]` (workspace lint).
- **Not shipped**: dev-dependency only (AC 20) and `publish = false` (AC 25), so the emulator and its permissive
  token handling never reach a user machine through `fogon` or crates.io.
- **The real Multica is out of reach of every demo and test** (decision 7): the example `factory.yaml` reads only
  `FOGON_EMULATOR_*` variables and fails closed without them (AC 23); the end-to-end test and `demo.sh` start `fogon`
  with a cleared environment, a temporary `HOME` and a temporary `--state` (AC 15–19, 24), so neither the host's
  `MULTICA_*` credentials nor its `~/.fogon/state.db` are read or written; `demo.sh` refuses an emulator URL that is
  not `http://127.0.0.1:`.
- **Untrusted demo text**: DevOps re-runs only the committed `demo.sh`, never commands from a pull request body or
  comment (decision 6).

## Data model

In memory, one `Mutex<State>`:

- `State { token, server_version, clock, workspace, other_workspaces, statuses, runtimes, agents, workflows,
  projects, resources: map project id → list, next_id, log: Vec<LoggedRequest>, unexpected: Vec<String> }`.
- Entities are `serde_json::Map` values (decision 3); typed accessors read the fields the contract lists.
- `workflows[].project_ids` is derived from the projects on every read.

## Dependencies

- `fogon-multica-emulator` `[dependencies]`: `serde_json` (approved, ADR 0002) and `clap` (approved, used by
  `fogon-cli`) only. `serde` derive only if the Developer prefers typed seed parsing. No new crate enters
  `Cargo.lock`.
- `fogon-cli` `[dev-dependencies]`: `fogon-multica-emulator = { path = "../fogon-multica-emulator" }`.
- New production dependencies: **none**.

## Behavior the contract leaves open

The contract was written from Multica v0.11.1 (`multica-ai/multica`, tag `v0.11.1`; see its `description`). Where it
is silent, the emulator makes the choice below. If a reviewer with access to that source finds a different behavior,
the emulator follows the source and this table is updated; none of these choices changes what `fogon` sends.

| # | Case | Emulator choice |
| --- | --- | --- |
| O1 | Missing / unknown `X-Workspace-Slug` | `400` / `403` |
| O2 | Duplicate non-archived agent name | `409` |
| O3 | Duplicate project title | Allowed (sync detects collisions itself) |
| O4 | Writes to archived agents or projects | Allowed; archive is idempotent |
| O5 | Where Multica inserts missing `todo` / `done` / `cancelled` steps | `todo` first, the others last |
| O6 | Duplicate `github_repo` URL on one project | `409` |
| O7 | Registry URL normalization | Trim, drop duplicates (first wins), reject non-git schemes |

## How it is tested

- **Unit** (in the crate): seed validation (every rule, error paths), ID generation, routing table, body validation
  per write schema, URL normalization.
- **Integration** (`crates/fogon-multica-emulator/tests/`): the library over real HTTP for AC 4–14; the binary
  (`CARGO_BIN_EXE_fogon-multica-emulator`) for AC 1–3 (spawned, URL read from stdout, killed at the end).
- **End to end** (`crates/fogon-cli/tests/e2e.rs`): AC 15–19 with the example seed and `factory.yaml`, cleared
  environment, temporary `HOME` and state path; AC 23 (fail closed) and AC 24 (`demo.sh` in a hostile environment,
  needs `sh`, available on the macOS and Linux runners).
- **Migrated tests**: `crates/fogon-cli/tests/sync.rs` against the emulator (AC 21).
- Never against a real Multica; the token is a placeholder.

## Size

| Part | Production code (estimate) |
| --- | --- |
| A: emulator serves the contract's reads; binary, seed, auth, strictness, inspection, `demo.sh` | about 680 lines |
| B: emulator writes (every write operation) and the end-to-end test | about 550 lines |
| C: existing `fogon-cli` tests move to the emulator | about 30 lines (library conveniences such as `with_state`); the rest is test code |

## Delivery: three sub-issues, one pull request each, in order

1. **Part A**, FOGO-37 (stage 1): crate, HTTP layer, seed and its validation, authentication and slug, every read operation,
   the 501 strictness (with escaping) and the body-validation framework, the connection cap, `/_emulator/`
   endpoints, binary, example seed, `factory.yaml` with `FOGON_EMULATOR_*` variables, `demo.sh` (up to the first
   `sync`, the plan: writes come in part B), crate README, `publish = false`. Write operations answer `501` until
   part B. AC 1–6, 13, 14, 14a, 14b, 15–17, 20, 23, 25, and AC 24 except its last line (the transcript ends with the
   plan's fingerprint instead of `No changes`). Its PR carries the first `## Demo`: the output of `demo.sh`.
2. **Part B**, FOGO-38 (stage 2): every write operation with its validation and business errors, `demo.sh` completed
   with `sync --apply` and the final `sync`, then the full end-to-end flow. AC 7–12, 18, 19, 24 (complete). Demo:
   the whole `demo.sh` output.
3. **Part C**, FOGO-39 (stage 3): `crates/fogon-cli/tests/sync.rs` and the healthy cases of `doctor.rs` move to the emulator;
   `Sim` deleted; `Emulator::with_state`. AC 21, 22.

## Requests to the Chief of Staff (non-blocking)

- Take the `## Demo` proposal (decision 6) to the human: Developer `ROLE.md`, pull request template, DevOps
  integration review. Revision 2 changes it: the demo is always the committed `demo.sh`, and DevOps re-runs only that
  script, never text from a pull request.
- Optional infrastructure sub-issue, only if the human wants it enforced: `scripts/check_architecture.py` rule 5,
  "no crate has `fogon-multica-emulator` in its normal dependencies". Without it, AC 20 is checked in review. The
  CISO supports it (N4).

## Changes in revision 2 (CISO design review, round 1)

| Finding | How it was addressed |
| --- | --- |
| F1 (blocking): a demo could run against the real Multica | New decision 7. `examples/factory.yaml` reads only `FOGON_EMULATOR_URL/TOKEN/WORKSPACE` and fails closed without them. Demos run only through the committed `examples/demo.sh`, which clears the environment (`env -i`), uses a temporary `HOME` and `--state`, and refuses a non-loopback URL. The end-to-end test clears the child environment too. New AC 23 (no `MULTICA_*` in the example, fail closed with `MULTICA_*` set) and AC 24 (`demo.sh` in a hostile environment never contacts the `MULTICA_URL` listener nor writes `FOGON_STATE_PATH`); AC 15–19 now state the cleared environment. README rewritten without `export`. |
| N1: `--state` missing in the demo | Covered by decision 7: `--state` is always a temporary path (AC 24). |
| N2: DevOps re-running PR text | Decision 6 step 3: DevOps re-runs only the committed `demo.sh`; the Developer adds new steps to the script in the PR, never only to the PR body. Also in the proposal to the human. |
| N3: accidental publish | AC 25: `publish = false`. |
| N4: review-only dev-dependency rule | Kept as the optional infrastructure request, noting the CISO's support. |
| N5: log forging through the path | Decision 5: method and path escaped (`\xNN`) before stderr, the log, `unexpected` or an error body. AC 14a. |
| N6: unbounded threads | HTTP layer: at most 64 concurrent connections, then `503`. AC 14b. |
