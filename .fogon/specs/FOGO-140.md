# FOGO-140: QA emulators over Unix sockets

Status: ready for design review. ADR 0016 is accepted (Option A + 2a, Andrew, 2026-12-08).

## Problem

D74 turned `allowLocalBinding` off for every role, so the Multica emulator cannot listen on `127.0.0.1` inside
QA's sandbox. The QA scenarios that start it (`doctor`, `init-machine`, `init-ssh-origin`, `init-wrong-answer`,
`login-tty`) cannot run live. QA needs a transport that the sandbox allows without opening the network.

The issue's premise that Unix sockets in the run directory are already allowed does not hold. ADR 0016 shows why:
the sandbox allows Unix sockets only under listed paths, and the run directory is longer than the 104-byte
socket path limit of macOS. The feature therefore includes one narrow change to QA's sandbox, subject to the
human's decision. The human approved it in ADR 0016.

## Scope

1. The Multica emulator can listen on a Unix socket (`--socket <path>`), as well as on TCP (default, unchanged).
2. `fogon qa run` starts the emulators on Unix sockets in a per-run directory under `~/.fogon/run/qa-sockets/`.
   It renders the placeholders and the environment so the binaries under test reach them through the socket.
3. The Multica adapter in `fogon` sends its requests over a Unix socket when `FOGON_MULTICA_SOCKET` is set and
   the base URL is loopback `http`.
4. `fogon install` lists `~/.fogon/run/qa-sockets` in QA's `network.allowUnixSockets` and
   `filesystem.allowWrite`, and in no other role's.
5. `docs/DESIGN.md`: the D74 row gets an amendment in the same pull request. It says that QA's sandbox gets
   `~/.fogon/run/qa-sockets` for Unix sockets only, still with no TCP, loopback or LAN opening. The reason column
   cites the human's answer on FOGO-140 (ADR 0016, "a-2a", 2026-12-08). No other decision row changes.

"The other emulators": `fogon-provider-emulator` and `fogon-agent-cli-emulator` are command-line programs on
stdin/stdout, and `fogon qa run` does not start them as servers. The Multica emulator is the only one that
listens. The runner's socket handling is written per emulator name (`<name>.sock`) so a future listening emulator
reuses it.

## Non-goals

- `allowLocalBinding` or `allowAllUnixSockets` for any role.
- Any sandbox change beyond the one directory in scope item 4.
- A Unix socket option in `factory.yaml`, in `--url` or in the prompts (ADR 0016, option 2b rejected).
- Windows: socket mode is Unix-only; on other platforms `fogon qa run` keeps TCP.
- Unix sockets for `fogond` or any real Multica.

## Behavior

### Emulator (`fogon-multica-emulator`)

- New flag `--socket <PATH>`, mutually exclusive with `--port`. Errors (exit 2, one line on stderr, nothing
  bound): both given; a relative path; a path longer than the platform limit; something already exists at the
  path; the parent directory missing.
- It binds a `std::os::unix::net::UnixListener` at the path, sets the socket file to mode `0600`, and prints one
  line when ready: `listening on unix:<PATH>`. The TCP line `listening on http://127.0.0.1:<port>` is unchanged.
- The same HTTP server (bounded heads, bodies and connections, `Connection: close`, timeouts) serves both
  transports: `http.rs` works on any stream that can read, write, shut down and set timeouts, not on `TcpStream`
  only.
- It removes the socket file when it exits on `SIGTERM` or `SIGINT`. If it is killed with `SIGKILL`, the runner
  removes the directory (below).

### Runner (`fogon qa run`)

- On Unix, `fogon qa run` uses socket mode by default. `--emulator-transport tcp` forces the current TCP mode
  (local development without the sandbox; CI may use either). On non-Unix platforms only TCP exists, and asking
  for `unix` is an error.
- Socket mode, for each run that starts an emulator:
  1. Creates `~/.fogon/run/qa-sockets/` if missing (mode `0700`), then `<16 random hex>/` (mode `0700`, created
     exclusively; an existing name is an error, not reused).
  2. Starts the emulator with `--socket <dir>/multica.sock` and accepts only the first line
     `listening on unix:<exactly that path>`. Anything else is refused, as `loopback_url` refuses today.
  3. Renders `{multica.url}` as `http://localhost`. It adds `FOGON_MULTICA_SOCKET=<dir>/multica.sock` to the
     environment of every step, after the scenario's own `env`.
  4. When the run ends (normally, on failure or on Ctrl-C), stops the emulator and removes the directory.
- The existing sweep (pids of a killed runner) also removes socket directories under `~/.fogon/run/qa-sockets/`
  whose recorded runner pid is no longer alive. It never follows symlinks and never deletes outside that
  directory.
- Scenario validation refuses a scenario whose `env` sets `FOGON_MULTICA_SOCKET`; only the runner sets it.
- Evidence does not show the socket path. Wherever the path appears in a transcript, the runner writes
  `{multica.socket}` instead, as it writes `{multica.token}` for the token today. `{multica.socket}` is only
  this redaction marker: scenarios cannot use it as a placeholder.

### Client (`fogon-multica`)

- When `FOGON_MULTICA_SOCKET` is set and not empty, `MulticaOrchestrator::build` uses
  `reqwest::ClientBuilder::unix_socket(path)` and no proxy.
- It refuses, with a `ConfigError` that does not contain the path or the URL, when:
  - the base URL is not plain `http` to `localhost`, `127.0.0.1` or `[::1]`;
  - the path is not absolute;
  - the platform has no Unix sockets.
  No request is sent in these cases. A real (`https`) Multica can never be redirected by the variable.
- The CLI reads the variable once at the entry point and passes it to the adapter as a value. The adapter does
  not read the process environment itself (testable with fakes, D42).
- `doctor` shows `orchestrator: localhost (via unix socket)` when the socket is in use, so the evidence shows the
  transport.

### QA sandbox (`fogon-claude-code` install)

- QA's rendered `settings.json` gets `~/.fogon/run/qa-sockets` in `sandbox.network.allowUnixSockets` and in
  `sandbox.filesystem.allowWrite`. No other role gets either entry. Nothing else in any role's sandbox changes.

## Acceptance criteria

1. **Premise probe (first, before the code):** in a sandbox rendered for QA by the new `fogon install`, a process
   can bind and connect to a Unix socket under `~/.fogon/run/qa-sockets/<dir>/`. A socket at
   `<run dir>/.fogon/tmp/x.sock` is refused. The probe result (commands and output) is recorded in the pull
   request. If the first part fails, stop and return to the Architect.
2. `qa/scenarios/doctor.yaml` passes with `fogon qa run` inside a Claude Code sandbox with QA's exact installed
   settings (no `allowLocalBinding`, no `allowAllUnixSockets`). Evidence is attached to the pull request.
3. The other four emulator scenarios (`init-machine`, `init-ssh-origin`, `init-wrong-answer`, `login-tty`) also
   pass in that sandbox, or the pull request names each failure that has a cause other than the transport and
   links an issue for it.
4. `fogon qa run --emulator-transport tcp` passes `doctor.yaml` outside the sandbox, as today. The emulator binary
   without `--socket` still listens on `127.0.0.1` and prints the same line.
5. The emulator with `--socket` answers the same requests as over TCP: the emulator's integration tests run the
   same request set over both transports.
6. The emulator refuses each invalid `--socket` case listed above with exit 2 and binds nothing.
7. The runner refuses an emulator's first line that is not exactly `listening on unix:<the path it gave>`.
8. After a run, normal or failed, the run's socket directory is gone. After a runner is killed with SIGKILL, the
   next run's sweep removes the stale directory. A test pins both.
9. A scenario whose `env` sets `FOGON_MULTICA_SOCKET` is refused by validation.
10. The adapter with `FOGON_MULTICA_SOCKET` set and an `https` or non-loopback base URL returns a `ConfigError`
    and sends nothing. The error text contains neither the path nor the URL.
11. The adapter with the variable set and `http://localhost` reaches a test server on a Unix socket: contract
    tests run over the socket.
12. The rendered `settings.json` of QA lists `~/.fogon/run/qa-sockets` in `allowUnixSockets` and `allowWrite`. No
    other role's does. The `fogon-claude-code` install tests pin this.
13. `docs/DESIGN.md` D74 carries the amendment of scope item 5 (checked in review).
14. `make check` is green.

## Data model

No persisted data. New runtime values: the socket directory, `~/.fogon/run/qa-sockets/<16 hex>/` (mode `0700`,
removed after the run), and the environment variable `FOGON_MULTICA_SOCKET` (absolute path).

## Contracts

No HTTP endpoint is added or changed: `.fogon/contracts/multica.yaml` and `multica-emulator.yaml` stay as they
are. The emulator's CLI (`--socket`, the ready line) is described in its `--help` and doc comment, as `--port` is
today.

## Error cases

| Case | Result |
|---|---|
| `--socket` and `--port` together, relative path, path too long, path exists, parent missing | emulator exit 2, one line, nothing bound |
| emulator does not print the expected unix line within 10 s | run fails: "the Multica emulator did not start within 10 s" or "did not report its socket" |
| `~/.fogon/run/qa-sockets` cannot be created (sandbox not reinstalled) | run fails with a line that names `fogon install` |
| `FOGON_MULTICA_SOCKET` with an `https` or non-loopback URL | `ConfigError`, nothing sent |
| `--emulator-transport unix` on a non-Unix platform | usage error |

## Security (for the CISO)

- **Trust boundary:** the QA sandbox runs code from pull requests. The new opening is Unix sockets (bind and
  connect) and file writes under `~/.fogon/run/qa-sockets`, for QA only. No TCP, loopback or LAN opening.
- **What QA's code could reach through it:** only sockets that exist under that directory. Only the QA runner
  creates them, and no other role can write there. Parallel QA runs on one machine can reach each other's
  emulator (fake seed data and placeholder token). `~/.fogon/run/sccache.sock` stays as it is today (connect
  only; `~/.fogon/run` itself is not writable).
- **Inputs:** `--socket` path (from the runner), the emulator's first line (checked exactly),
  `FOGON_MULTICA_SOCKET` (checked: absolute path, loopback `http` URL only), scenario `env` (the variable is
  reserved).
- **Secrets:** the seed's placeholder token goes over the socket in clear, as it goes over loopback TCP today.
  The variable never applies to an `https` Multica, so a real token cannot be sent to a socket by mistake.
- **Cleanup:** the runner deletes only inside `~/.fogon/run/qa-sockets/`, without following symlinks.

## Testing

- **Unit:** emulator flag validation and the ready line; runner parsing of the ready line; placeholder and
  environment rendering in socket mode; validation of the reserved variable; adapter config refusals.
- **Integration:** emulator request set over TCP and over a socket. Adapter contract tests over a socket
  (dev-dependency `tempfile` only). Runner start/stop/cleanup and the sweep with a fake stale directory. Install
  render tests for QA and the other roles.
- **E2E:** `fogon qa run qa/scenarios/doctor.yaml` in both transports, plus the sandboxed run of AC1–AC3, done by
  QA, with evidence in the pull request.

## Dependencies

No new production dependency. `std::os::unix::net::UnixListener` (emulator) and
`reqwest::ClientBuilder::unix_socket` (approved `reqwest` 0.13.5, available on Unix without a new feature).

## Size

One pull request, about 420 lines of production code: emulator transport and flag ~140, runner socket mode,
cleanup and sweep ~180, adapter selection and CLI wiring ~60, install render ~20, validation ~20. It is under the
800-line guideline, so no split. There are no carried review findings to place: CISO N2 on FOGO-138 is the
security review itself (AC1–AC3 give it its evidence).
