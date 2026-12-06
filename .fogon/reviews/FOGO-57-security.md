# FOGO-57 security review (CISO)

PR: https://github.com/fogondev/fogon/pull/33 (`fogon/FOGO-57` → `develop`), reviewed at head `735f878`
(feature commit `e5f4228`). Threat model: `.fogon/reviews/FOGO-57-design.md` (spec revision 2).

**Verdict: approved (0 blocking, 3 non-blocking).**

## Scanners (CI, `security` workflow run 47640678577, head `735f878`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146054118706 | pass: "no leaks found" |
| semgrep (`p/default`) | 146054118673 | pass: 334 rules on 272 files, 0 findings |
| trivy (fs, HIGH/CRITICAL) | 146054118473 | pass: clean, no security findings |

The other required checks on the same head (run 47640678652: architecture, coverage, deny, lint, test) pass too.
`Cargo.lock` adds no external package: only workspace edges (`fogon-host-runtime` → `fogon-core`, `serde`,
`serde_json`; `tempfile` as a dev-dependency).

## Manual review against the threat model

- **Process execution** (`crates/fogon-host-runtime/src/probe.rs`): `Command::new(<absolute path>)`, constant args
  (`--version`, `["auth", "status"]`), no shell, `stdin` and `stderr` null, `stdout` piped and read through
  `take(64 KiB)` then drained to a sink. Deadline polled with `try_wait`; on timeout the child is killed and reaped,
  and the reader is only awaited with `recv_timeout(remaining)`, so doctor stays bounded. No `Debug` or log of the
  `Command` or of the environment. OK.
- **Environments**: probe 1 removes every `MULTICA_*` and `FOGON_*` variable and adds `CLAUDE_CONFIG_DIR`; since
  `factory.yaml` only accepts `${MULTICA_*}`/`${FOGON_*}` references, this covers the orchestrator token (D1
  resolved, canary test `the_multica_token_is_not_handed_to_the_provider_cli`). Probe 2 does `env_clear()` then
  `PATH`, `CLAUDE_CONFIG_DIR` and `HOME` if set. OK.
- **Answer parsing** (`answer.rs`): struct with only `loggedIn: bool` and `authMethod: Option<Value>`, no
  `flatten`/catch-all, so account fields are skipped; exit code cross-checked; failure reasons are fixed strings
  with the exit code only; `AuthMethod` validated in core (`unknown` otherwise). Raw stdout/stderr never returned.
  Tests cover the full answer table and a secret e-mail in non-JSON output. OK.
- **Binary lookup** (`lookup.rs`): empty and relative `PATH` entries skipped (D5 resolved, tested with `.`, the empty
  entry and a relative path to a real `claude`); resolved once in `check_logins`, same absolute path for both
  probes. OK.
- **Sanitizer** (`sanitize.rs`): drops `Cc` and the `Cf` set (bidi, zero-width, BOM, tags), trims, cuts at 200 chars
  on a char boundary (D3 resolved, U+202E/U+200B test). The `--dir` value in messages goes through core's `safe`;
  check names are built from fixed role/provider ids. OK.
- **Role dirs**: `symlink_metadata`, symlink / not a dir / missing reported and not probed; other I/O errors report
  only the error kind. OK.
- **Usage errors before side effects** (`fogon-cli/src/doctor.rs`, `doctor_host.rs`): `--host` validated against
  the factory (must be `type: host`) and `--dir`/`HOME` before `config::connect` and before any spawn; exit 2;
  `--dir` requires `--host`. OK.
- **Emulator** (dev-only): sibling script used only when `argv[0]` is absolute (N1 resolved, tested); still not a
  normal dependency of any shipped crate.
- **Demo** (`examples/demo.sh`, read only, not run by any agent: script execution is blocked by role policy):
  every `fogon` call under `env -i` with a temp `HOME`, a `PATH` holding only the fake `claude`, fake token
  `fake-token-for-demo`, placeholder Multica token, loopback URL check, and a grep that fails the demo if the token or
  the fake e-mail is printed. No real host name, token or personal path. OK.
- **Secrets in the diff**: only fake values (`fake-token-for-test`, `fake-token-for-demo`, `mul_placeholder_token`,
  `agent@example.invalid`). OK.

## Blocking findings

None.

## Non-blocking findings

### S1: a timed-out probe can leave a grandchild running (D2, partial)

- **Where**: `crates/fogon-host-runtime/src/probe.rs` (`run`, timeout branch).
- **Issue**: only the direct child is killed. A wrapper or Node CLI that forked keeps running (and holding the pipe)
  after doctor reports the timeout. Doctor itself stays bounded, so this is hygiene, not a hang.
- **Fix (follow-up, optional)**: `std::os::unix::process::CommandExt::process_group(0)` is safe std; killing the group
  needs `kill(2)` with a negative pid, which needs `unsafe` or `libc` (both outside the rules today). Accepted as a
  residual; reconsider if a provider CLI is seen leaving processes behind.

### S2: owner-mismatch hint not implemented (D4)

- **Where**: `crates/fogon-cli/src/doctor_host.rs`; README.
- **Issue**: the README says to run as the agents' user, but nothing warns when a role dir belongs to another user,
  so a run as the wrong user could let Claude Code create files there owned by that user.
- **Fix (optional)**: print a hint when a role dir's owner differs from the current uid. The human's first run on
  the Mac mini (`sudo -u fogon -i ...`) follows the README.

### S3: environment filter compares a lossy name

- **Where**: `crates/fogon-host-runtime/src/probe.rs`, `build`, `ChildEnv::Inherited`.
- **Issue**: the name is converted with `to_string_lossy()` and the lossy string is passed to `env_remove`; a
  non-UTF-8 variable name starting with `MULTICA_` would be matched but a different name removed, so it would pass
  through. Not reachable through `factory.yaml` (references are validated identifiers).
- **Fix**: compare `name.as_encoded_bytes()` with the prefixes and call `env_remove(&name)` with the original
  `OsString`.

## Design findings status

| Finding | Status |
| --- | --- |
| D1 Multica token to the CLI | resolved, tested |
| D2 grandchildren and the timeout | partial: bounded wait done; group kill not possible without `unsafe`/`libc` (S1) |
| D3 `Cf` characters | resolved, tested |
| D4 writes under the config dir | README note done; hint not done (S2) |
| D5 relative `PATH` entries | resolved, tested |
| N1 emulator bare `argv[0]` | resolved, tested |

## Gaps

- `examples/demo.sh` has not been run by anyone (Developer and DevOps policy guards block scripts); the PR's `## Demo`
  section is empty. The same three cases run in the end-to-end tests in CI. Running it is the human's call.
- Manual check pending (human, read-only): `sudo -u fogon -i fogon doctor --host local` on the Mac mini.
