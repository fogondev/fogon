# FOGO-37 security review (CISO)

Pull request: https://github.com/fogondev/fogon/pull/20 (`fogon/FOGO-37` -> `develop`), head `9d861ff`.
Threat model: `.fogon/reviews/FOGO-31-design.md` (rounds 1 and 2).
Result: **approved**, 0 blocking findings, 5 non-blocking.

## Scanners (CI, `security` workflow, run 47618492599, head `9d861ff`)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 145983971880 | success |
| semgrep (`p/default`) | 145983971843 | success |
| trivy | 145983971691 | success |

No high or critical result to explain. The only token in the diff is the documented placeholder
`mul_placeholder_token` (seed, `demo.sh`, README).

## Checked against the threat model

- **Loopback only (AC 2)**: `lib.rs:48` binds `Ipv4Addr::LOCALHOST`; `--port` chooses only the port.
- **Token never in output (AC 3, 13)**: `State::dump` replaces it with `<redacted>` (`api.rs:321`); the log records
  method, path, status and body, never headers; the 401 body is a fixed `unauthorized`; seed errors on the token
  never echo its value (`seed.rs:110`), and JSON parse and file read errors are fixed strings that do not echo seed
  content (`seed.rs:50`, `seed.rs:71`).
- **Auth and slug (AC 4, 5)**: every route but `/api/config` needs the exact bearer, including `/_emulator/*`
  (`api.rs:381`); the slug check comes before every workspace operation.
- **Limits (AC 14, 14b)**: head 64 KiB, body 8 MiB, chunked refused, 10 s per-read timeout, 64 connections then
  503 (`http.rs:17-20`, `http.rs:56`). The slot counter is touched only by the single accept thread and released
  by `Drop`, so there is no race.
- **Log injection (AC 14a)**: method and path are `\xNN`-escaped at parse time (`http.rs:192`, `ids.rs:50`),
  backslash included, so every stderr line, `unexpected` entry and 501 body is safe. Logged bodies only go out
  JSON-encoded.
- **Panics**: `catch_unwind` plus poison recovery (`http.rs:94`, `http.rs:34`).
- **Not shipped (AC 20, 25)**: `fogon-cli` gets the crate under `[dev-dependencies]` only; `publish = false` is
  inherited from the workspace (`Cargo.toml:12`). `Cargo.lock` against `origin/develop` adds only the
  `fogon-multica-emulator` package itself: no new third-party crate.
- **Demo isolation (design F1, AC 23, 24)**: `examples/factory.yaml` reads only `FOGON_EMULATOR_*`; `demo.sh` runs
  emulator and `fogon` under `env -i` with `PATH`, a temporary `HOME` and `--state`, refuses a non-loopback URL,
  quotes every expansion and its trap removes only the `mktemp -d` directory. `e2e.rs` uses `env_clear()`, and
  AC 23 and AC 24 set `MULTICA_*` to a tripwire listener and a sentinel token and assert no connection, no sentinel
  in output and `FOGON_STATE_PATH` untouched. Design note R2-N2 (emulator under `env -i`) is done.
- **No network or filesystem writes** in the emulator; it reads only the seed path it is given.

## Blocking findings

None.

## Non-blocking findings

- **N1, slot holding**: the read timeout is per `read`, so a local client trickling one byte every few seconds
  keeps a slot indefinitely, and 64 such clients make the emulator answer 503 to everyone. The 503 is also written
  from the accept thread, so a client that does not read stalls accepting for up to 10 s. Accepted for a loopback
  dev tool (as the spec accepts); a total per-request deadline would close it if it ever matters.
- **N2, memory**: up to 64 x 8 MiB request bodies in flight, and the request log keeps every body for the life
  of the process. Fine for tests and demos; do not reuse this server for long-running processes.
- **N3, token comparison** is not constant time (`api.rs:381`). The token is a public placeholder on loopback,
  so there is nothing to time. Not worth changing.
- **N4, seed key names in error lines**: unknown seed keys appear in `seed: <path>: ...` lines without escaping
  (only `resources.<project>` is escaped). The seed author is the trusted caller, so no boundary is crossed;
  escaping all of them would be consistent.
- **N5, for part B (FOGO-38)**: the transcript ends at the plan, so design note R2-N1 (validate the fingerprint
  read from `sync` output before passing it to `sync --apply`) is still open and must be checked when part B adds
  that step to `demo.sh`.
