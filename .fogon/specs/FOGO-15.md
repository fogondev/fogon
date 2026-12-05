# FOGO-15: `fogon doctor` against Multica

Status: ready for design review. Every ADR it depends on is accepted.
Contract: `.fogon/contracts/multica.yaml` (Multica endpoints the adapter consumes).
ADRs: `.fogon/adr/0001-rust-workspace-stack.md` (accepted, records D30/D41/D42/D44),
`.fogon/adr/0002-http-client-and-async-runtime.md` (accepted: reqwest + rustls with `ring`, tokio, serde).

## Problem

A user who sets up Fogón has no way to know whether Fogón can talk to their Multica: wrong URL, wrong token and
wrong workspace all fail later and far from the cause. `fogon doctor` answers that in one command. It is also the
first use case of the MVP that does real I/O, so it introduces the first adapter (`fogon-multica`, D5, D27) and
the wiring pattern for the CLI (D41).

## Scope

- `fogon-core`: two new variants in `OrchestratorError` (below). `run_doctor` keeps its behavior.
- `fogon-multica`: an `Orchestrator` implementation whose `version()` calls the Multica REST API.
- `fogon-cli`: a `doctor` subcommand that reads the configuration from the environment, builds the adapter,
  runs `fogon_core::factory::application::run_doctor` in process and prints the report.

## Non-goals

- `factory.yaml`, `sync`, runtimes, memory, `login`.
- Other `Orchestrator` methods.
- Any change to the quality gate configuration by the Developer (the `deny.toml` license change, if ADR 0002 needs
  it, is a separate DevOps task; see Delivery).
- Retries, proxies configuration beyond what the HTTP client does by default, custom CA files.
- Logging or tracing (nothing is logged in this feature).

## Behavior

### Configuration (`fogon-cli`)

Read from the process environment, the same names as `env_example`:

| Variable | Rule |
| --- | --- |
| `MULTICA_URL` | Required, non-empty. Absolute URL with scheme `https`, or `http` only when the host is `localhost`, `127.0.0.1` or `::1`. No user info (`user:pass@`), no query, no fragment. One trailing `/` is removed. A path prefix is kept (Multica behind a reverse proxy at `/multica`). |
| `MULTICA_API_TOKEN` | Required, non-empty. |
| `MULTICA_WORKSPACE` | Required, non-empty (workspace slug). |

Empty or whitespace-only counts as missing. When one or more are missing, the CLI reports **all** missing names in
one message and runs no check. A value is never echoed back, not even an invalid URL (it may contain a secret in its
user info).

### Adapter (`fogon-multica`)

Public surface (names are the Developer's choice, the shape is not):

- A constructor taking the base URL, the token and the workspace slug, returning an error for an invalid URL
  (the URL rules above live here, so every future entry point gets them). The CLI maps that error to its message.
- A way for tests to set a shorter request timeout. Defaults: connect timeout 5 s, whole request 10 s.
- The type implements `Orchestrator`. Its `Debug` output never contains the token (print `***` or omit it).

`version()` does, in this order, following `.fogon/contracts/multica.yaml`:

1. `GET {base}/api/workspaces` with `Authorization: Bearer <token>` and `X-Workspace-Slug: <workspace>`.
   The `Authorization` header value is marked sensitive in the HTTP client.
   - 200 and an entry whose `slug` equals the configured workspace (exact match) → continue.
   - 200 without that entry → `OrchestratorError::WorkspaceNotFound(<workspace>)`.
   - 401 or 403 → `OrchestratorError::Unauthorized`.
2. `GET {base}/api/config` **without** `Authorization` (public endpoint; the token is not sent where it is not
   needed).
   - 200 → `server_version` with one leading `v` removed (`v0.11.1` → `0.11.1`). Missing or empty → `unknown`.
3. For both requests:
   - Connection refused, DNS failure, TLS failure or timeout → `OrchestratorError::Unreachable(<reason>)`. The
     reason is short and human (`connection refused`, `timed out after 10s`, `TLS error: ...`) and names the base
     URL. It never contains the token.
   - Redirects are not followed. Any 3xx, any other non-2xx status, a body that is not the JSON in the contract,
     or a body larger than 1 MiB → `OrchestratorError::UnexpectedResponse(<reason>)`, where the reason names the
     method, the path and the status (`GET /api/config returned HTTP 502`). Response bodies are never copied into
     the reason.
   - Unknown JSON fields are ignored.

### Port (`fogon-core`)

`OrchestratorError` gains:

- `WorkspaceNotFound(String)`, displayed as
  `workspace '<slug>' not found, or the account is not a member of it`.
- `UnexpectedResponse(String)`, displayed as `unexpected response from the orchestrator: <reason>`.

Existing variants and their messages do not change. `run_doctor` already turns any error into a failed check.

### CLI output (`fogon doctor`)

stdout gets one line per check, in order: `ok   <name>: <detail>` or `FAIL <name>: <reason>`.

```text
$ fogon doctor
ok   orchestrator connection: version 0.11.1
$ echo $?
0
```

```text
$ fogon doctor
FAIL orchestrator connection: the orchestrator rejected the credentials
$ echo $?
1
```

Missing configuration goes to stderr, with exit code 1 and no check run:

```text
$ fogon doctor
error: missing environment variables: MULTICA_API_TOKEN, MULTICA_WORKSPACE
```

Exit codes: `0` every check passed; `1` a check failed or the configuration is missing or invalid; `2` usage error
(clap's default). The runtime for the async use case is a current-thread runtime built in `main` (per ADR 0002).

## Acceptance criteria

Each one is checked by a test named in "How it is tested".

1. AC1: With a healthy Multica (workspace listed, `server_version: "0.11.1"`), `fogon doctor` prints
   `ok   orchestrator connection: version 0.11.1` and exits 0.
2. AC2: `server_version: "v0.11.1"` is reported as `0.11.1`; a missing `server_version` as `unknown`.
3. AC3: A 401 or 403 from `/api/workspaces` gives `FAIL orchestrator connection: the orchestrator rejected the
   credentials` and exit code 1.
4. AC4: A token that is valid but whose account is not a member of `MULTICA_WORKSPACE` gives
   `FAIL orchestrator connection: workspace '<slug>' not found, or the account is not a member of it` and exit 1.
5. AC5: A URL where nothing listens gives `FAIL orchestrator connection: orchestrator unreachable: ...` and exit 1,
   within the request timeout.
6. AC6: A server that does not answer within the timeout gives an `orchestrator unreachable` failure mentioning the
   timeout.
7. AC7: A 5xx, a 3xx, a non-JSON body or a body over 1 MiB gives `FAIL ... unexpected response from the
   orchestrator: ...` naming the path and status, and exit 1. The body text does not appear in the output.
8. AC8: With one, two or three of the variables missing or empty, stderr names exactly the missing ones, no request
   is sent, and the exit code is 1.
9. AC9: An invalid `MULTICA_URL` (not a URL, scheme other than http/https, `http` to a non-loopback host, user
   info, query or fragment) exits 1 with a message naming `MULTICA_URL` and not echoing its value; no request is
   sent.
10. AC10: The token value never appears in stdout or stderr in any of AC1–AC9, nor in the `Debug` output of the
    adapter nor in the `Display` of any `OrchestratorError` it returns.
11. AC11: `/api/workspaces` receives `Authorization: Bearer <token>` and `X-Workspace-Slug: <workspace>`;
    `/api/config` receives no `Authorization` header.
12. AC12: `fogon doctor --help` exits 0 and describes the command; `fogon --help` lists `doctor`.
13. AC13: `make check` is green, including coverage ≥ 80 % and the architecture check (`fogon-multica` depends only
    on `fogon-core` among workspace crates; `fogon-core` gains no dependency).
14. AC14: The only new production dependencies are those in ADR 0002 (`reqwest` and `serde` in `fogon-multica`,
    `tokio` in `fogon-cli`), and `Cargo.lock` contains no `aws-lc-rs` or `aws-lc-sys` (checked in review and with
    `cargo tree`).

## Data model

No persistence. In memory only:

- Adapter configuration: base URL (validated), token (secret, redacted `Debug`), workspace slug.
- Responses: `AppConfig { server_version: Option<String> }`, `Workspace { slug: String }` (other fields ignored).

## Error cases

| Situation | Result |
| --- | --- |
| Variable missing or blank | stderr lists missing names, exit 1, no request |
| Invalid `MULTICA_URL` | stderr names `MULTICA_URL`, value not echoed, exit 1, no request |
| Connection refused, DNS, TLS, timeout | `Unreachable`, exit 1 |
| 401 / 403 | `Unauthorized`, exit 1 |
| Workspace not in the list | `WorkspaceNotFound`, exit 1 |
| 3xx, other 4xx, 5xx, bad JSON, body > 1 MiB | `UnexpectedResponse`, exit 1 |

## Security

- **Inputs:** three environment variables (trusted: set by the local user); HTTP responses from Multica (untrusted
  network input: parsed into fixed types, unknown fields ignored, size capped at 1 MiB, never echoed).
- **Trust boundary:** the network between the CLI and Multica. `https` is required except for loopback, so the
  token is never sent in clear over a network. Redirects are not followed, so the token is never forwarded to
  another host.
- **Secrets:** `MULTICA_API_TOKEN` (full access to the Multica account, D32). It is sent only to
  `/api/workspaces`, as a sensitive header; it is never printed, logged, put in an error, or included in `Debug`.
  The CLI does not read `.env` files.
- **Least data:** the doctor reads only `slug` and `server_version`.
- **Supply chain:** the new production crates of ADR 0002, checked by cargo-deny (advisories, licenses, sources).

## New production dependencies (D39, approved in ADR 0002)

Approved by the human; nothing else may be added without a new approval:

- `reqwest` (in `fogon-multica`), no default features, JSON and rustls TLS with the `ring` crypto provider: HTTP
  client with timeouts and TLS for the self-hosted Multica.
- `serde` with `derive` (in `fogon-multica`): deserialize the two JSON responses into fixed types.
- `tokio` (in `fogon-cli`), `rt` and `macros` only if needed: run the async use case in `main`; it is already the
  workspace's test runtime and the planned daemon runtime.

Already approved and reused: `async-trait`, `thiserror`, `clap`. Constraints from ADR 0002: no direct
`serde_json`; no `aws-lc-rs`/`aws-lc-sys` in `Cargo.lock`; if selecting `ring` needs another direct crate (for
example `rustls`), stop and ask through the Chief of Staff. The extra licenses are added to `deny.toml` by DevOps
(approved), not by the Developer.

Development-only (no approval needed): a simulated HTTP server crate for tests (for example `wiremock` or
`httpmock`), and `tokio` test features in `fogon-multica`.

## How it is tested

- **Unit (`fogon-core`):** `Display` of the two new `OrchestratorError` variants; `run_doctor` with a fake returning
  each variant fails the check with that message (extends the existing tests in `factory/application/doctor.rs`).
- **Unit (`fogon-multica`):** URL validation table (AC9 cases, trailing slash, path prefix, loopback http);
  `Debug` of the adapter does not contain the token (AC10).
- **Contract / integration (`fogon-multica`, `tests/`):** a simulated HTTP server on `127.0.0.1` implementing
  `.fogon/contracts/multica.yaml`; never a real Multica. Cases: AC1, AC2, AC3 (401 and 403), AC4, AC5 (a port with
  nothing listening), AC6 (server delays longer than an injected short timeout), AC7 (500, 302, non-JSON, oversize
  body), AC11 (headers asserted on the received requests), AC10 (token absent from every returned error).
- **CLI as a user runs it (`fogon-cli/tests/cli.rs`):** the `fogon` binary with an explicit environment (the three
  variables removed from the inherited environment first) against a simulated server started by the test: AC1,
  AC3, AC4, AC5, AC8, AC9, AC12; every case asserts the token is in neither stdout nor stderr (AC10) and checks the
  exit code.
- **E2E against a real Multica:** none in CI. The human may run `fogon doctor` with their `.env` as a smoke check.
- **CI:** `make check` (AC13).

## Delivery

- Stage 1, DevOps sub-issue ("Allow the TLS licenses of ADR 0002 in deny.toml"): adds to `deny.toml` exactly the
  license identifiers cargo-deny reports for `reqwest` + rustls with `ring`, nothing else, in its own pull request
  to `develop`.
- Then one pull request from the Developer to `develop` with the three crates, based on `develop` after the DevOps
  change is merged.
