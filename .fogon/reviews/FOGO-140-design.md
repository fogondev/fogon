# FOGO-140 design review (CISO)

Gate: design_review. Branch `fogon/FOGO-140` at `c441707`. Inputs: `.fogon/specs/FOGO-140.md`,
`.fogon/adr/0016-qa-emulator-sockets.md` (accepted, A + 2a, human answer 2026-12-08), `docs/DESIGN.md` D74,
`crates/fogon-multica/src/lib.rs` (client builder), `crates/fogon-cli/src/prepare_run.rs` (`~/.fogon/run` staging),
`crates/fogon-claude-code/src/install/render.rs`.

**Result: approved.** No blocking findings. Six non-blocking findings, each checked again at security_review.

## Threat model

| Item | Notes |
|---|---|
| Assets | Integrity of QA's verdict (evidence from emulator scenarios); the trusted `~/.fogon/run` tree (`sccache.sock`, `prepare-run` staging, which relies on "outside every sandbox's writes"); real Multica tokens held by `fogon`. |
| New opening | QA only: Unix-socket bind/connect and file writes under `~/.fogon/run/qa-sockets`. No TCP, loopback or LAN. No other role changes. Approved by the human (ADR 0016). |
| Trust boundary | QA's sandbox runs pull-request code, including the binary under test and the scenarios. Everything it can write under `qa-sockets` is attacker input. |
| Inputs | `--socket` path (runner), emulator ready line (checked exactly), `FOGON_MULTICA_SOCKET` (absolute path, loopback `http` only), scenario `env` (variable reserved), contents of `qa-sockets` (pid records, directory entries, symlinks). |
| Secrets | Only the seed's placeholder token crosses the socket. The variable is refused for `https` or non-loopback URLs, and the client keeps `redirect::Policy::none()` and `no_proxy()` for plain http (checked in `lib.rs:209-216`), so a real token is not redirected. |

## Abuse cases and how the spec handles them

1. **Redirecting a real Multica connection with the variable.** Handled: refused unless the base URL is loopback
   `http`, `ConfigError` without the value, nothing sent (AC10). See N3 for the URL forms to pin.
2. **Opening other local sockets (Docker, Multica daemon, fogond).** Handled: `allowAllUnixSockets` and
   `allowLocalBinding` rejected; only one directory listed (AC12).
3. **Replacing `sccache.sock` or writing into `prepare-run`.** Handled: `~/.fogon/run` stays non-writable; only
   the `qa-sockets` subpath is added. See N4 for the AC1 probe to prove it.
4. **Path-length and relative-path tricks.** Handled: absolute path required, platform limit checked, short fixed
   root.
5. **Symlink or planted entries in `qa-sockets` making the runner delete or bind elsewhere.** Partly handled
   ("never follows symlinks"). See N2.
6. **Cross-run tampering between concurrent QA runs.** Understated in the spec. See N1.

## Findings

### N1 (non-blocking): cross-run integrity, not just confidentiality

- **Where:** spec "Security (for the CISO)", residual risks; ADR 0016 Option A cons.
- **Issue:** `qa-sockets` is the first directory every QA task can write that is shared across tasks. All QA runs
  share one uid, so `0700` and random names do not separate them. PR code in run X can list run Y's directory,
  rename Y's `multica.sock` away and bind its own server at that path (Y's `fogon` then talks to X's server and
  Y's evidence is forged), or delete it (Y fails). The spec only says runs "can reach each other's emulator (fake
  seed data)". This is not blocking: a stronger cross-task write channel already exists (`~/.cargo/registry` and
  `~/.cargo/git` are writable by every role, see N6), and the impact is limited to QA evidence of concurrent runs.
- **Fix:** state the integrity risk (forged or failed evidence of a concurrent QA run) in the spec's residual
  risks and in the D74 amendment. Cheap detection in the runner: record the socket's `(dev, ino)` after the ready
  line, check it is unchanged and still a socket before each step and at the end, and fail the run if not. Say in
  the D74 amendment that emulator-scenario evidence is not isolated between concurrent QA runs.

### N2 (non-blocking): harden the root and the sweep against planted entries

- **Where:** spec "Runner", steps 1 and 4 and the sweep.
- **Issue:** QA can write anything in `qa-sockets`, including symlinks, files with forged pid records and
  directories with non-hex names. If `qa-sockets` itself is missing, QA code could create it as a symlink.
- **Fix:** `fogon install` (run by the human, outside the sandbox) creates `~/.fogon/run/qa-sockets` with mode
  `0700`. The runner checks it with `symlink_metadata` before use (a real directory, owned by the current uid, no
  group/other bits), as `prepare_run::staging` does. The sweep only considers entries named exactly
  `[0-9a-f]{16}` that are real directories (lstat), removes with `std::fs::remove_dir_all` (symlink-safe), and
  treats the recorded pid as untrusted (a forged record can at most delete another run's directory, which QA can
  do anyway; it must never widen what is deleted). Pin with tests: a symlink entry, a non-hex name and a symlinked
  root are left alone or refused.

### N3 (non-blocking): pin the loopback check against URL tricks

- **Where:** spec "Client", AC10.
- **Fix:** reuse `config::parse_base_url` and `is_plain_http` (parsed host equality, not string prefixes). AC10
  tests include `http://localhost.example.com`, `http://localhost@example.com`, `http://127.0.0.1.nip.io`,
  `HTTPS://localhost`, an empty and a relative variable, and check no connection is attempted. Also say whether
  `for_run` (real task tokens) needs the variable at all; if no scenario uses it, honor the variable only in
  `new`/`with_timeouts`.

### N4 (non-blocking): make the AC1 probe also prove the negative cases

- **Where:** AC1.
- **Fix:** in the same QA-rendered sandbox, also show that binding at `~/.fogon/run/x.sock`, writing into
  `~/.fogon/run/prepare-run` and replacing `~/.fogon/run/sccache.sock` are refused, and, with the Developer's
  rendered settings, that a socket under `qa-sockets` cannot be bound or connected. The installed permissions only
  change when the human reinstalls; the probe must say which rendered file it used.

### N5 (non-blocking): socket mode and creation order

- **Where:** spec "Emulator".
- **Fix:** bind inside the `0700` per-run directory (so the window before `chmod 0600` is not reachable through
  the directory permissions of other users); never `unlink` an existing path before binding (the spec already
  refuses an existing path; keep it that way, no "remove stale socket and retry").

### N6 (non-blocking, pre-existing, out of scope): shared writable cargo caches

- **Where:** `crates/fogon-claude-code/src/install/render.rs:162` (`allow_write: ["~/.cargo/registry",
  "~/.cargo/git", "~/.npm"]`).
- **Issue:** pull-request code in QA can modify extracted crate sources in `~/.cargo/registry/src` (cargo does not
  re-verify extracted sources), which every later build of every role uses. Not introduced here; noted because it
  sets the baseline for N1.
- **Fix:** a separate issue for the Chief of Staff if not already tracked (for example a per-role or per-run
  `CARGO_HOME` for QA).

## Checks that always apply

- **Allow-list sweep:** the change adds a path, not a tool. No tool reads configuration from `~/.fogon/run`
  (grep: only `sccache.sock` in `render.rs` and `prepare-run` staging in `prepare_run.rs`). `prepare-run` is a
  sibling path and stays outside QA's writes. Nothing outside QA's sandbox connects to sockets in `qa-sockets`.
- **Agent-writable input:** covered by N1 and N2 (everything under `qa-sockets` and the ready line are treated as
  attacker input; the ready line check is exact, AC7).
- **New dependencies:** none (std `UnixListener`, approved reqwest 0.13.5 `unix_socket`).
