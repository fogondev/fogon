# FOGO-140 security review (CISO)

Gate: security_review. PR #106 (draft), head `e777b58` (code identical to `faf0d92`). Inputs: QA report
(`.fogon/reviews/FOGO-140-qa.md`, imported from QA's verdict attachments), the design review
(`.fogon/reviews/FOGO-140-design.md`), `gh pr diff 106`.

**Result: approved.** No blocking findings. One condition for the human at The Pass (P1).

## Scanners (CI, `security` workflow, run 47984374252 on `e777b58`)

| Scanner | Job | Result |
|---|---|---|
| gitleaks | 147201091873 | pass |
| semgrep (`p/default`) | 147201091979 | pass |
| trivy | 147201091621 | pass |

No high or critical results to explain. Other checks on `e777b58` (run 47984374365): lint, architecture,
deny and coverage pass. `test` was still pending when I looked; it passed on `faf0d92` (run 47983948188), which has
the same code.

## Hand review against the threat model

| Area | Code | Verdict |
|---|---|---|
| Sandbox opening | `install/render.rs`: `~/.fogon/run/qa-sockets` added to `allowUnixSockets` and `allowWrite` only when `policy.role == "qa"`; other entries unchanged; `install.rs` tests pin QA and the other roles | OK, matches ADR 0016 / D74 amendment |
| Root created outside the sandbox | `install/mod.rs`: `fogon install` creates `~/.fogon/run` and `qa-sockets` as `0700` dirs | OK (N2) |
| Variable redirecting a real Multica | `fogon-multica/src/lib.rs` `build`: refuses with `InvalidSocket` before anything else when the path is not absolute or the URL is not plain http loopback (`is_plain_http`); `redirect::Policy::none()` and `no_proxy()` kept; error text carries neither value. `tests/socket.rs` pins `https://localhost`, `HTTPS://localhost`, `localhost.example.com`, `localhost@example.com`, `127.0.0.1.nip.io`, relative, empty and `../` paths | OK (N3) |
| Scope of the variable | `fogon-cli/src/config.rs` `orchestrator_for` is used only by `attempt` (the `new` path); `for_run` (real task tokens) never honors it | OK (N3) |
| Reserved variable | `FOGON_MULTICA_SOCKET` added to the reserved names in scenario validation (test in `validate_tests.rs`); runner appends it after the scenario env | OK |
| Ready line | `qa-runner/src/process.rs:178`: exact `listening on unix:<given path>` or refuse | OK (AC7) |
| Emulator bind | `emulator/src/lib.rs` `check_socket_path` (absolute, length limit, parent exists, nothing at path via lstat), bind with no unlink-and-retry, `chmod 0600` inside the `0700` run dir, remove on failure; emulator spawned with `env_clear()` | OK (N5) |
| Per-run directory | `qa-runner/src/sockets.rs`: root lstat-checked (real dir, own uid, mode exactly 0700), 16-hex name from `/dev/urandom`, exclusive `mkdir 0700`, an existing name never reused, `remove_dir_all` on drop | OK (N2) |
| Sweep | `qa-runner/src/sweep.rs` `sweep_sockets`: same root check, only real directories of the uid named `[0-9a-f]{16}`, `remove_dir_all` (symlink-safe); tests plant a symlink to a victim, a bad name and a plain file, and a symlinked, open or foreign root | OK (N2) |
| Evidence | socket path replaced by `{multica.socket}` in transcripts (test in `run_tests.rs`) | OK |
| New dependencies | only `tempfile` as a dev-dependency of `fogon-multica` (`Cargo.lock` +1 line); no production crate | OK (D39) |
| Secrets in errors | `ConfigError::InvalidSocket` and `describe` name the variable, not its value | OK |

### Kill and bound sentences checked against code

- "Removed when the run ends": `SocketDir` drop → `remove_dir_all`; the emulator removes its socket on stop. The
  emulator does **not** delete the socket on SIGTERM/SIGINT (no signal crate, D39). This is a stated difference from
  the spec, and the runner's directory removal plus the sweep cover it. Acceptable.
- "Sweep removes stale dirs of killed runners": owner record → `owner_alive`; no record → only after
  `NO_OWNER_GRACE`. The owner record is untrusted (QA-writable). A forged one can at most delete another run's
  directory, which QA code can already do (see N1).

## Design findings, status

| ID | Status |
|---|---|
| N1 cross-run integrity | Risk stated in the D74 amendment ("la evidencia ... no queda aislada entre corridas de QA concurrentes"). Detection by `(dev, ino)` not built. Accepted as residual: non-blocking in design, same uid, and a stronger shared channel exists (N6). |
| N2 root and sweep hardening | Done, tested. |
| N3 URL tricks, `for_run` | Done, tested. |
| N4 negative probe | **Not run** (see P1). |
| N5 bind order | Done. |
| N6 shared cargo caches | Pre-existing, out of scope; still open for the Chief of Staff to track. |

## Condition for the human (P1, non-blocking for this gate)

QA could not run AC1 to AC4 live: the installed `fogon` predates the PR, and QA's sandbox has not been
reinstalled. The sandbox change only takes effect when the human runs `fogon install` again. The control (the
rendered settings) is pinned by tests. Its live effect on Seatbelt has not been observed. After merging and
reinstalling, before the brigade relies on it, run once in QA's sandbox:

1. `fogon qa run qa/scenarios/doctor.yaml` (and the other four emulator scenarios) passes.
2. Negative cases (N4): binding a socket at `~/.fogon/run/x.sock`, writing into `~/.fogon/run/prepare-run` and
   replacing `~/.fogon/run/sccache.sock` all fail from QA's sandbox. From another role's sandbox (for example the
   Developer), binding or connecting under `~/.fogon/run/qa-sockets` fails.

If any negative case succeeds, the opening is wider than ADR 0016 approved: revert the QA entries in
`render.rs` and reinstall.
