# FOGO-31 design review (CISO)

Spec: `.fogon/specs/FOGO-31.md`. Contract: `.fogon/contracts/multica-emulator.yaml` 1.0.0 (commits `f34db8d`,
`40ce16f` on `fogon/FOGO-31`). `.fogon/contracts/multica.yaml` 1.1.0 is unchanged. No ADR.
Result: **rejected**, 1 blocking finding, 6 non-blocking.

The emulator itself is well designed. It binds to loopback only and that can't be changed. It has no filesystem
writes and starts no processes. The token is redacted from every output, with an acceptance check for it
(AC 3, 13, 19). It has size and time limits on requests (AC 14) and recovers from a handler panic. It is a
dev-dependency only (AC 20). It does not reuse the adapter's types. Requests outside the contract fail loudly and
are recorded. The blocking gap is in the demo procedure the spec introduces (decision 6 and the crate README).
Nothing ties that procedure to the emulator, so it does not enforce the issue's rule "never against a real Multica".

## Threat model

- **Assets**: the human's real Multica (its data, and the token that reaches it); the human's real `fogon` state
  database (`~/.fogon/state.db`, the adopted IDs); the integrity of the verification itself (a demo or an end-to-end
  test that passes for the wrong reason); public pull request text (`## Demo` sections are published).
- **Inputs**: the seed file (written by the person or test that starts the emulator; validated); HTTP requests
  from any local process (untrusted); the environment of the shell that runs `fogon` during a demo; PR text that
  DevOps would act on (decision 6, step 3).
- **Trust boundaries**: the loopback socket (any local uid can reach it while it runs); the process environment
  between the agent runtime and `fogon`; the PR description between the Developer and DevOps.
- **Secrets**: only a placeholder token, handled as a real secret. It is never printed, logged, dumped or put in
  an error line.
- **Abuse and failure cases considered**: a demo or test reaching a real Multica; a real token leaking into
  emulator logs or a published demo; local-process abuse of the port (token guessing, resource exhaustion, browser
  CSRF and DNS rebinding); log injection through the request path; the emulator reaching a shipped binary;
  pollution of the real state database; DevOps running commands taken from a PR body.

  Covered by the spec: the loopback bind (AC 2); the token check with a 401 everywhere except `/api/config`
  (AC 4); no token in any output (AC 3, 13, 19); oversized and chunked requests (AC 14); panics; the end-to-end
  test setting all three `MULTICA_*` variables explicitly ("Security"); not being shipped (AC 20).

  Browser CSRF and DNS rebinding are not exploitable. Every endpoint except `/api/config` needs a bearer header,
  a browser can't attach one cross-origin without a CORS preflight, and that preflight (`OPTIONS`) answers 501.

## Blocking findings

### F1: the demo procedure is not tied to the emulator

- **Where**: spec "Example seed and demo" (the example `factory.yaml` uses `${MULTICA_URL}`, `${MULTICA_API_TOKEN}`,
  `${MULTICA_WORKSPACE}`; the README uses `export ...` and then separate `fogon ...` lines), and decision 6 (every PR
  that changes a command runs this demo).
- **Issue**: the example `factory.yaml` reads the same three environment variables a real `factory.yaml` uses to
  reach the human's Multica. Only an `export` line in the README points them at the emulator. Agents run each
  shell command in a fresh shell that inherits the runtime's environment, and `export` does not carry over to the
  next tool call. A Developer or DevOps agent that copies the README sequence across several calls runs `doctor`,
  `adopt` and `sync` with whatever `MULTICA_*` values that environment holds. The same happens to a human whose
  shell already exports the real values. In both cases the demo talks to the real Multica with the real token,
  and its output (host, entity names, IDs) goes into a public PR. `sync --apply` would then try writes there.
  Today the only thing that keeps these variables pointed at the emulator is a convention. Decision 6 makes this
  demo routine in every PR, so the rule of this issue ("never against a real Multica") needs a control that fails
  closed. `fogon` already fails closed when a referenced variable is unset (`load.rs:194`), so a cheap control is
  available.
- **Fix**:
  1. The example `factory.yaml` reads only emulator-specific variable names that a real setup never defines, for
     example `${FOGON_EMULATOR_URL}`, `${FOGON_EMULATOR_TOKEN}` and `${FOGON_EMULATOR_WORKSPACE}`. If you prefer,
     put the placeholder token and the workspace slug in the file as literals, and keep only the URL (dynamic
     port) as a variable. A missing variable then stops `fogon` instead of falling back to the real Multica.
  2. Each line of the README demo sets the variables and `--state` on the same command line as `fogon` (or uses a
     small committed script that starts the emulator, reads the URL from its first stdout line and runs the
     sequence). The demo must not depend on state carried between shells.
  3. A new acceptance criterion: the example `factory.yaml` references no `MULTICA_*` variable. The end-to-end
     test runs `fogon` with `MULTICA_URL`, `MULTICA_API_TOKEN`, `MULTICA_WORKSPACE` and `FOGON_STATE_PATH` removed
     from its environment (`env_remove`) and passes `--state` to a temporary path, so it can't pass by reading the
     host's values.

## Non-blocking findings

- **N1, real state database**: `--state` defaults to `$FOGON_STATE_PATH`, then `~/.fogon/state.db`. Entries are
  scoped by `multica:<url>/<workspace>`, so a demo without `--state` does not overwrite the real entries. It does
  add a new scope to the human's real database on every port. The fix in F1.2 covers this. Say it in the README
  too: "always pass `--state` to a temporary path".
- **N2, DevOps re-running demos (decision 6, step 3)**: a PR body is untrusted text (prompt injection). DevOps
  should re-run the documented sequence from the committed README or script against the PR's seed, not commands
  copied from the PR description. Please add this to the proposal the Chief of Staff takes to the human.
- **N3, `publish = false`**: set `publish = false` in `crates/fogon-multica-emulator/Cargo.toml`, so the crate,
  which accepts any client that has its placeholder token, can't be published by accident. Cheap, and it
  complements AC 20.
- **N4, architecture rule**: I support the optional `check_architecture.py` rule ("no crate has
  `fogon-multica-emulator` in its normal dependencies"). A review-only check of AC 20 is easy to miss in a large
  diff.
- **N5, log injection**: the stderr line and the `unexpected` entries include the request path, which comes from
  the client. Escape control characters and non-printable bytes in the path before writing it, so a local client
  can't forge emulator log lines. This matters because the end-to-end test asserts on that output.
- **N6, connection exhaustion**: one thread per connection with no cap. A local process can exhaust threads. This
  is accepted for a dev tool, as the spec says. A cap such as 64 concurrent connections, with a 503 above it,
  would be cheap if the Developer wants it.

## Checks on the acceptance criteria

The security-relevant criteria exist: AC 2 (loopback), 3, 13 and 19 (no token leaks), 4 and 5 (auth and slug), 14
(limits) and 20 (not shipped). F1 adds the missing one about isolating the demo and the test from the environment.
None of the open-behavior choices O1–O7 has a security impact.

---

# Round 2 (revision 2, commit `8e738ee`)

Result: **approved**, 0 blocking findings, 2 non-blocking notes for the Developer.

## F1: fixed

- Decision 7: `examples/factory.yaml` reads only `FOGON_EMULATOR_URL/TOKEN/WORKSPACE`. I checked that the factory
  loader accepts that namespace (`load.rs:186`, `MULTICA_*` and `FOGON_*`) and fails closed on an unset variable
  (`load.rs:194`). The token must be a variable reference (`load.rs:239`), so literals were not an option. The
  variable names are the right control.
- The demo runs only through the committed `demo.sh`. It uses `env -i` with only `PATH`, a temporary `HOME`, the
  three emulator variables, a temporary `--state`, and the example `--config`. It refuses a URL that does not start
  with `http://127.0.0.1:` and stops the emulator on exit. The token is shown by name, never by value.
- The end-to-end test clears the child environment (AC 15–19 preamble).
- AC 23 (fail closed with `MULTICA_*` set and a counting listener) and AC 24 (`demo.sh` in a hostile environment:
  no connection to the listener, sentinel token in no output, `FOGON_STATE_PATH` not written) test the control
  rather than just describing it. That is what I asked for.

## N1–N6: all taken

- N1 is covered by decision 7.
- N2: DevOps re-runs only the committed `demo.sh`, and new demo steps go into the script in the PR.
- N3: AC 25, `publish = false`.
- N4: kept as the optional infrastructure request.
- N5: `\xNN` escaping of method and path everywhere, AC 14a, contract `LoggedRequest.path`.
- N6: 64 connections, then 503, AC 14b.

## New surface reviewed: `demo.sh`

- `FOGON_BIN` and `FOGON_EMULATOR_BIN` come from the caller, who already runs code on that machine. No privilege
  boundary is crossed.
- `env -i` keeps `PATH`, which is needed to find `sh` utilities. `fogon` is invoked by an explicit path, so `PATH`
  does not choose which `fogon` runs.

## Non-blocking notes for the Developer (no spec change needed)

- **R2-N1**: in `demo.sh`, check that the fingerprint read from the `sync` output matches its expected format
  before passing it to `sync --apply`. Quote every variable expansion. Under `set -u`, the cleanup trap removes only
  the directory `mktemp -d` returned, never a path built from an empty variable.
- **R2-N2**: the emulator child that `demo.sh` starts also inherits the caller's environment. That is harmless,
  because the emulator reads no environment variables, but start it through `env -i` as well for symmetry.
