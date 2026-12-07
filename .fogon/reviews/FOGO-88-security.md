# FOGO-88 security review (CISO)

## Pass 1: PR #62, head `6a920ba`: **approved**

Reviewed the diff of `fogon/FOGO-88` against `develop` (`crates/fogon-daemon/src/{main,app,connection,store}.rs`,
`crates/fogon-daemon/tests/api.rs`, `crates/fogon-mcp/src/serve.rs`, the Cargo files). I checked it against
spec FOGO-85 "Core design" (Process and options, Connection file, Request checks, Error model), AC1–AC15 and the
FOGO-85 design review (threat model, N5).

### Scanners (CI workflow `security`, run 47729688878 on `6a920ba`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146335965846 | success, "no leaks found" |
| semgrep (`p/default`) | 146335965795 | success, 339 rules on 554 files, 0 findings |
| trivy (HIGH, CRITICAL) | 146335965509 | success, clean |

`deny` passed too. It covers the new crates in `Cargo.lock`: `axum`, `axum-core`, `matchit` (FOGO-87 exception),
`httpdate`, `mime`, `ryu`, `serde_path_to_error`, `serde_urlencoded`. These match ADR 0015 / D58. axum is built
with no `ws` and no `macros`.

### Controls checked in the code

| Control (spec) | Where | Verdict |
| --- | --- | --- |
| Bind on loopback only | `main.rs` `TcpListener::bind(("127.0.0.1", port))` | ok |
| Token: 32 bytes from `getrandom`, hex, new at every start | `connection.rs` `Connection::new` | ok |
| File `0600` through a `create_new` temp file and a rename; dir `0700` when created; refused when group or others can write it or another user owns it | `write_private`, `prepare_dir`, `check_owner` | ok (N1) |
| `exe` = canonical path of the running binary (CISO N5) | `current_exe` + `canonicalize`; AC1 test compares to `CARGO_BIN_EXE_fogond` | ok |
| A start that fails before the server runs writes no file; the file is removed on stop, only when it still holds our token | `run` order; `remove` | ok (N2) |
| Host exact `127.0.0.1:<port>` / `localhost:<port>` | `check` | ok |
| Origin exact allow-list; a value that is not UTF-8 is refused; `null` and `*` cannot be configured | `envelope`, `parse_origin` | ok |
| Preflight only from an allowed origin, before the token check; never `*`, never `Allow-Credentials` | `check`, `preflight` | ok |
| Bearer token, constant-time compare (only the length can leak, and the length is public) | `same` | ok |
| POST: JSON content type, then a 16 KiB body cap that also holds for chunked bodies | `to_bytes(body, MAX_BODY)` | ok |
| `no-store` + `nosniff` on every response, error responses included | `envelope` | ok |
| No secret in responses or logs: the Multica token is resolved and dropped; the kitchen leaves out `token` and `personality`; the orchestrator URL cannot hold user info (`parse_base_url`), nor can repo URLs (`check_repo_url`) | `load`, `kitchen` | ok (AC14 test) |
| The test keychain cannot reach a release binary | `store.rs`: feature + `debug_assertions` + `compile_error!` | ok |
| `fogon-mcp` still opens no socket | `serve.rs` builds its runtime with `enable_time()` only; the no-socket test is unchanged and passes on Linux CI. This narrows the runtime: an improvement | ok |

### Blocking findings

None.

### Non-blocking findings

- **N1 (`connection.rs` `publish`).** The temp file name `fogond.json.<pid>.tmp` is predictable, and it is opened
  with `create_new`. If an earlier run with the same pid crashed between the write and the rename, its file is still
  there, so the start fails with "cannot write" and leaves the old (dead) token on disk. The directory is private,
  so this is about robustness, not about an attacker. Expected: remove a leftover temp file of this name first, or
  add a random suffix.
- **N2 (`main.rs` `stop_signal`).** If the signal handlers cannot be registered, the daemon waits forever. A
  `SIGTERM` then kills it without removing the connection file (a stale file whose token is already worthless).
  Expected: fail at start, before writing the file, when `signal()` fails.
- **N3 (tests).** The "directory not owned by the user" branch of AC3 has no test, because a test cannot create a
  directory owned by another user without root. The code check (`check_owner`) is correct. Nothing to do, for the
  record.

### Carried notes (still open, not in C1's scope)

- FOGO-85 N5 / AC49b: C1 writes `exe`. The app's pid, owner, `exe` and start-time check must land with the desktop
  app's connection code, and W5's design check confirms it before W5 merges.
- FOGO-85 N3: the desktop app's link and image rules and its strict CSP stay requirements of the desktop app issue.
