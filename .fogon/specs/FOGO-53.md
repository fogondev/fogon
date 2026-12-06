# FOGO-53 (part 2): follow-ups from the onboarding, doctor and metrics gates

Status: ready for design review (2026-12-06).
Part 1 (items 1–2, 4–6, 12–13) merged in PR #30 without a spec. This spec covers only the second pull request.
Contracts: none. No HTTP endpoint is added or changed; no change to the Multica contract.
ADRs: none. No new production dependency, no hard-to-reverse decision.
Depends on: FOGO-50 (PR #27, `fogon login`, `fogon-keyring`, test keychain), FOGO-57 (PR #33, `doctor --host`),
FOGO-56 (PR #32, provider emulator), FOGO-41/45 (price table). All merged on `develop`.
Sources of the findings: `.fogon/reviews/FOGO-50-security.md` (S1–S5), `.fogon/reviews/FOGO-57-security.md` (S2, S3),
`.fogon/reviews/FOGO-56-security.md` (N1), and the human's comments on FOGO-53 (items 3, 14, 17).

## Problem

The security gates of FOGO-50, FOGO-56 and FOGO-57 left non-blocking findings, and the human's manual test of PR #27
found two onboarding traps:

- On the agents' machine, the agents' user has neither the `MULTICA_*` variables nor the Multica token, so
  `fogon doctor --host <runtime>` cannot even load `factory.yaml` and the host checks never run.
- A `~/.fogon/factory.yaml` that takes url, token and workspace from `${MULTICA_*}` cannot be loaded by
  `fogon login` when those variables are unset. `login` silently prompts for the URL and workspace, stores the token
  in the Keychain, and then `doctor` fails with "environment variable MULTICA_URL is not set". Nothing explains that
  the stored token is used only when the file has no `token:` line, and that the URL and workspace must then be plain
  values in the file.

## Scope

| # | Item | Where (today) |
| --- | --- | --- |
| 3 | Document that Claude Haiku 5.5 costs of runs with prompts over 100K tokens are underestimated (human: option A, keep the rate) | `crates/fogon-core/src/metrics/domain/cost.rs` (`DEFAULTS`), `fogon stats` help, README |
| 7 | FOGO-50 S1: warn when the test keychain is selected; a release build cannot select it | `crates/fogon-cli/src/store.rs` |
| 8 | FOGO-50 S2: `orchestrator: <host> (from <path>)` before the token prompt | `crates/fogon-cli/src/login.rs` |
| 9 | FOGO-50 S3: `--token-stdin` guidance; fix the PR #27 demo text | `login.rs` (`LoginArgs`), README, PR #27 description |
| 10 | FOGO-50 S4: crate docs say to filter `keyring*` log targets | `crates/fogon-keyring/src/lib.rs` |
| 11 | FOGO-50 S5: match the exact keychain status code | `crates/fogon-keyring/src/lib.rs` (`refused`) |
| 14 | FOGO-57: `doctor --host` runs the host checks without the orchestrator variables or token | `fogon-cli` `doctor.rs`, `config.rs`; `fogon-core` `doctor.rs` |
| 15 | FOGO-57 S2: hint when a role dir's owner is not the current user. S3: env names compared as bytes | `fogon-host-runtime` `lib.rs`, `probe.rs`; core host checks |
| 16 | FOGO-56 N1: the "never a normal dependency" test sees renamed and workspace dependencies | `crates/fogon-provider-emulator/tests/binary.rs` |
| 17a | `login` says when `factory.yaml` exists but cannot be loaded, and what to change | `login.rs`, `config.rs` |
| 17b | The error for unset `MULTICA_*` variables mentions the Keychain alternative | `config.rs` (`load`) |
| — | `factory.example.yaml` and README explain both ways to give the token | docs |

## Non-goals

- **17c (`login --write-config`) is not done.** It is optional in the issue. Writing the URL and workspace into the
  user's file means editing YAML in place: the only YAML library (ADR 0003, `serde-saphyr`) deserializes only, so a
  round trip would drop the user's comments and layout, and a hand-made line editor is fragile for a low-priority
  convenience. 17a and 17b already tell the user the two lines to change. It can be its own issue if the human wants
  it.
- No new dependency, no change to the Multica contract, no per-request usage storage, no new price.
- FOGO-57 S1 (grandchild of a timed-out probe) stays an accepted residual.
- No change to the quality gate configuration (`Makefile`, `deny.toml`, `.github/`, `scripts/`, `[workspace.lints]`).
- No change to how the token is resolved (`resolve_token`): the variable still wins and the keychain is never read
  when the file names one.

## Behavior

### Item 3: Haiku 5.5 long prompts (documentation only)

The rate in `DEFAULTS` does not change. The same note, in substance, goes in three places:

- A doc comment next to the `claude-haiku-5-5` row of `DEFAULTS` in `cost.rs`.
- The long help of `fogon stats` (the `Stats` variant doc comment in `crates/fogon-cli/src/main.rs`).
- The `fogon stats` section of `README.md`.

Text (adapt to the place): "Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate. Fogón stores token usage
per run, not per request, so it cannot tell which requests crossed that line and uses the base rate: the estimated
cost of Haiku 5.5 runs with prompts over 100K tokens is lower than the bill." No number for the higher rate is written
(it would go stale; the pricing page is the source).

### Item 7: the test keychain is loud and cannot reach a release build

- When `store::open` selects the directory store (feature `test-credential-store`, `debug_assertions`, and
  `FOGON_TEST_CREDENTIAL_STORE` set), the command prints once on stderr, before anything else it prints:
  `warning: using the test keychain in <dir> (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files`.
  `<dir>` is the value of the variable (a path the test chose; never a token). Pass the stderr writer into `open`
  (preferred) rather than adding an `#[allow(clippy::print_stderr)]`.
- A compile-time guard in `store.rs`:
  `#[cfg(all(feature = "test-credential-store", not(debug_assertions)))] compile_error!("...")` with a message that
  says the test keychain must never be built into a release binary. Today no target builds release with
  `--all-features` (`make check` builds debug), so the gate is unaffected; a future release workflow that does will
  fail to compile instead of silently shipping a code path that is dead today.

### Item 8: where the URL came from, before the token prompt

`login` prints the orchestrator line on stdout **before** it reads the token (prompt or `--token-stdin`), not after:

- URL from `factory.yaml`: `orchestrator: <host> (from <path>)`, `<path>` as `doctor` prints it (the located file).
- URL from `--url` or from the URL prompt: `orchestrator: <host>`.

The line is printed once; the line printed today after the token is read goes away. The token prompt keeps naming the
host (`Multica token for <host>: `).

### Item 9: `--token-stdin` guidance

- `LoginArgs::token_stdin` help: "Read the token from one line of standard input, for example
  `fogon login --token-stdin < token-file` or piped from a password manager. Never `echo` the token: it stays in
  your shell history."
- README gets a section "Logging in: `fogon login`" (see "Docs" below) with the same advice and no `echo $TOKEN |`
  example anywhere.
- The Developer edits the description of the merged PR #27 (`gh pr edit 27 --body-file ...`): the Demo line
  `echo $TOKEN | fogon login ... --token-stdin --no-input` becomes
  `fogon login --url <url> --workspace acme --token-stdin --no-input < token-file`. Nothing else in that body changes.

### Item 10: keyring logging

One sentence in the `fogon-keyring` crate docs (`//!` of `lib.rs`): if a `log` or `tracing` subscriber is ever
installed in a Fogón binary, it must filter out the `keyring*` targets (library messages can carry entry data).

### Item 11: exact keychain status codes

Root cause found while specifying: on macOS the platform error inside `keyring_core::Error::PlatformFailure` is a
`security_framework::base::Error`, whose `Display` prints the system **message** ("User canceled the operation.")
and prints `error code <n>` only when there is no message. `refused(&source.to_string())` therefore almost never sees
`-128`, and a "Deny" in the Keychain dialog is reported as `Failed` instead of `Denied`. Its `Debug` always has the
code: `Error { code: -128, message: "..." }`.

New behavior of `map_error` / `refused`:

- Read the status code from the `Debug` form of the source (`format!("{source:?}")`): the integer right after
  `code: `, up to the next character that is not a digit (an optional leading `-`). Parse it as `i32`.
- `Denied` exactly when the code is `-128` (`errSecUserCanceled`) or `-25293` (`errSecAuthFailed`). Any other code, no
  code, or a text that does not parse is `Failed`, as today.
- The text is still looked at and never shown or stored; the error is still dropped.
- Linux (Secret Service) is unchanged: its errors have no such code and stay `Failed` / `Unavailable` as today.

### Item 14: `doctor --host` without the orchestrator variables or token

Only with `--host`. Without `--host` the behavior is today's, plus the hint of 17b.

1. `doctor --host` loads `factory.yaml` with an environment wrapper (in `fogon-cli`, next to `WithoutToken`) that
   **records** every referenced variable that is unset or blank and answers it with a placeholder. Variable
   references are only allowed in `orchestrator.url`, `orchestrator.token` and `orchestrator.workspace`, so every
   recorded name is an orchestrator variable. Any other problem of the file is still an error (exit 1), as today.
2. If any variable was recorded, the orchestrator is **skipped**: no adapter is built, no keychain is read, no
   request is sent, the state is not read, and the placeholders never leave the process. The report has one check:
   `skip orchestrator connection: MULTICA_URL, MULTICA_API_TOKEN are not set (not needed for the host checks)`
   (the recorded names, in file order, deduplicated).
3. Otherwise doctor connects as today. If the file has no `token:` line and the keychain has no entry for the host,
   or cannot be read (`TokenError`), the orchestrator is skipped the same way, with the reason
   `skip orchestrator connection: no Multica token for <host> for this user (not needed for the host checks)` or
   `... cannot read the token from <store>: <reason> (not needed for the host checks)`. Without `--host` these stay
   errors, as today.
4. When the orchestrator is skipped, the `orchestrator: <host> (from <path>)` and `credentials:` lines are not
   printed (there may be no resolved host), the runtime checks are not run, and the host checks run as today.
5. Exit code: a skipped check is not a failure. 0 when every check that ran passed, 1 otherwise, 2 on a usage error
   (unchanged: `--host` and `--dir` are still validated before anything is spawned).

Core changes (`fogon-core`, `factory::application::doctor`):

- `CheckStatus` gets a third variant `Skipped(String)`; `DoctorReport::is_healthy` counts it as healthy. The CLI
  prints it as `skip <name>: <reason>`.
- `run_doctor` takes the orchestrator as a value that is either "connect with this `&dyn Orchestrator`" or "skip, with
  this reason" (shape left to the Developer, e.g. `enum OrchestratorAccess<'a> { Connect(&'a dyn Orchestrator),
  Skip(String) }`). With `Skip` it never calls the orchestrator and adds only the skipped check before the host checks.

### Item 15: role dir owner hint, env names as bytes

**S3.** In `probe::build`, `ChildEnv::Inherited`: compare `name.as_encoded_bytes()` with the prefixes `b"MULTICA_"`
and `b"FOGON_"`, and call `command.env_remove(&name)` with the original `OsString`. No lossy conversion. Extract
the selection of names into a pure function so it can be tested without changing the process environment.

**S2.** For each role config dir that exists and is a directory (the ones that are probed today), when its owner uid
differs from the uid of the process running doctor, the report gets a note (not a failure, never changes the exit
code), printed after the checks:

`hint: <role dir> belongs to uid <owner>, not to the user running doctor (uid <current>): run doctor as the agents' user, for example: sudo -u <user> -i fogon doctor --host <runtime>`

(`<user>` literally, as a placeholder: Fogón does not map uids to names.) One hint per role dir.

- Owner: `std::os::unix::fs::MetadataExt::uid()` of the `symlink_metadata` already read for the dir.
- Current uid: there is no safe std API for `getuid` and `unsafe` is forbidden, and `libc`/`nix` would be new
  dependencies. So the adapter runs `/usr/bin/id -u` (absolute path, present on macOS and Linux) **once per doctor
  run**, through the existing bounded `probe::run` with a cleared environment (no `PATH`, no `HOME`, no
  `CLAUDE_CONFIG_DIR`), and parses one decimal `u32` from the first line. If it cannot run, times out, exits non-zero
  or prints anything else, no owner hint is given (silently: the hint is best effort).
- The adapter reports the two uids; core builds the wording (the port type change is the Developer's choice, e.g. an
  optional owner mismatch on each login status).
- For testability, the adapter can take the current uid from an injected source (a constructor parameter or a test
  seam) instead of running `id`; the default runs `id`.

### Item 16: the emulators are never a normal dependency

Replace the line scan in `is_not_a_normal_dependency_of_any_crate` with `cargo metadata --no-deps --offline
--format-version 1` (run with `env!("CARGO")`, from the workspace root), parsed with `serde_json` (already a
dependency of the crate). For every workspace package and every entry of its `dependencies`, the dependency's `name`
(the real package name, even when renamed; workspace-inherited entries are already resolved per member) must not be
`fogon-provider-emulator`, `fogon-agent-cli-emulator` or `fogon-multica-emulator` unless its `kind` is `"dev"`. This
covers renames (`emu = { package = "..." }`), `[workspace.dependencies]` inheritance (`x.workspace = true`), build
dependencies and target-specific tables. The failure message names the package, the dependency and its kind.

### Item 17a: `login` with a `factory.yaml` that cannot be loaded

When the located `factory.yaml` exists but does not load (with the `WithoutToken` environment `login` already uses),
`login` prints on stderr, **before** asking or reading anything:

```text
warning: <path> cannot be loaded, so its URL and workspace are not used:
  <one line per problem, as `doctor` prints them: "<field>: <message>", or the source error>
hint: the token that `fogon login` stores is used only when <path> has no `token:` line. To use it, remove the
  `token:` line and write `url:` and `workspace:` as plain values; or set the variables the file names.
```

Then it continues as today (flags, then prompts, then `--no-input` usage errors). Problem lines are the existing
`ConfigIssue`/source error texts, which never hold an environment value. When the file does not exist, nothing is
printed (today's behavior). When it loads, today's `note:` about `${VAR}` stays.

### Item 17b: the hint for unset orchestrator variables

`config::load` (shared by `doctor`, `sync`, `stats`, `adopt`, `forget`) loads through the recording wrapper of item 14
without placeholders. When the load fails and at least one variable was recorded as unset, after the error lines it
prints:

```text
hint: set those variables, or keep the token in the keychain instead: remove the `token:` line from <path>,
  write `url:` and `workspace:` as plain values, and run `fogon login`.
```

Detection is structural (the wrapper's record), not matching the error text.

### Docs

- `README.md`, section "Configuration: `factory.yaml`": the token is either a `${MULTICA_*}`/`${FOGON_*}` reference
  or absent (then `fogon login` stores it in the system keychain). The current text says it "must be a reference".
- `README.md`, new section "Logging in: `fogon login`": what it asks and in which order, that the stored token is
  used only when the file has no `token:` line, that url and workspace must then be plain values, `--token-stdin`
  advice (item 9), `fogon logout`.
- `README.md`, `doctor --host` section: the skipped orchestrator check (item 14) and the owner hint (item 15).
- `factory.example.yaml`: the comment above `token:` says it is optional (omit it to use `fogon login`), and that with
  `fogon login` the `url:` and `workspace:` should be plain values.

## Acceptance criteria

Each is checked by a test through the crate's public interface (binary tests run `fogon` as a user does, with the
Multica emulator and the test keychain), unless it says otherwise.

1. With the test keychain selected, every `fogon login`/`logout` run prints
   `warning: using the test keychain in <dir>` on stderr, exactly once. (`tests/login.rs`)
2. `cargo check -p fogon-cli --release --features test-credential-store` fails to compile with the guard's message;
   `make check` is unchanged and green. (Checked by DevOps at integration and by review: no compile-fail harness is
   added.)
3. `login` with the URL from `factory.yaml` prints `orchestrator: <host> (from <path>)` on stdout before the token is
   read; with `--url` it prints `orchestrator: <host>`; the line appears once. (A test whose stdin token reader
   records the stdout length at the moment it is called, or an equivalent ordering check.)
4. `fogon login --help` shows the `--token-stdin` text with `< token-file` and the warning against `echo`; no file in
   the repository contains `echo $TOKEN | fogon login`.
5. The `fogon-keyring` crate docs contain the `keyring*` log target sentence. (Review.)
6. `refused` / `map_error` unit tests: `Error { code: -128, message: "User canceled the operation." }` and
   `Error { code: -25293, message: "..." }` are `Denied`; `Error { code: -1280, ... }`, `Error { code: -12800 }`,
   `Error { code: 128 }`, `Error { code: -61 }`, a text without `code:` and `OSStatus -128` in a message-only text are
   `Failed`. On macOS only, a test builds a real `security_framework::base::Error::from_code(-128)` inside
   `PlatformFailure` and gets `Denied` (`security-framework` as a macOS-only **dev**-dependency at the version already
   in `Cargo.lock`; it runs on the Developer's Mac, not in Linux CI).
7. `doctor --host local` with a `factory.yaml` whose url, token and workspace are `${MULTICA_*}` and none of them set:
   exit 0 when the host checks pass, output has
   `skip orchestrator connection: MULTICA_URL, MULTICA_API_TOKEN, MULTICA_WORKSPACE are not set (not needed for the host checks)`,
   the host check lines, no `orchestrator:` line, and the Multica emulator receives no request.
8. `doctor --host local` with a file without `token:` and an empty test keychain: the orchestrator is skipped with the
   `no Multica token for <host> for this user` reason, the keychain is read (`calls.log` has `get`), no request is
   sent, exit 0 when the host checks pass. With the keychain failing (`FOGON_TEST_CREDENTIAL_STORE_FAIL=unavailable`)
   the reason is the `cannot read the token` text.
9. `doctor --host local` with all variables set and a reachable emulator behaves as today (orchestrator checked).
10. `doctor` **without** `--host` and with the variables unset: exit 1, the existing error lines, then the 17b hint.
    The same hint appears for `fogon sync` with the variables unset. With a file that fails for another reason only
    (for example an unknown provider), no hint.
11. `doctor --host` with a file that has a non-variable problem (unknown provider): exit 1, error lines, no host check
    runs.
12. Core unit tests: `run_doctor` with the skip value never calls the orchestrator (the fake records no call), has one
    `Skipped` check, runs the host checks, and `is_healthy()` is true when those pass.
13. Probe environment: the name filter is a pure function (names in, names to remove out) with a unit test: given
    `MULTICA_X`, `FOGON_X`, `PATH` and an `OsString` built with `OsStrExt::from_bytes(b"MULTICA_\xff")`, it returns
    exactly the three Fogón names, the non-UTF-8 one byte for byte. (`std::env::set_var` is `unsafe` in edition 2024
    and `unsafe` is forbidden, so the test does not change the process environment.) The existing canary test that
    the child does not see the Multica token keeps passing.
14. Owner hint: with an injected current uid different from the owner of an existing role dir, the report has the
    hint line for that dir and the exit code does not change; with the same uid, no hint; when the current uid is
    unknown, no hint. A test checks that the default source (`/usr/bin/id -u`) returns the uid that owns a file the
    test just created.
15. The emulator dependency test fails on a fixture manifest set with a renamed normal dependency, a
    `workspace = true` normal dependency and a build dependency on an emulator, and passes on the real workspace.
    (Parse a recorded `cargo metadata` JSON fixture for the failing cases; run real `cargo metadata` for the passing
    one.)
16. `login` with an existing `factory.yaml` that uses unset `${MULTICA_URL}`/`${MULTICA_WORKSPACE}`: stderr has the
    `cannot be loaded` warning with the field lines and the hint, before any prompt; with `--url`, `--workspace`,
    `--token-stdin` and `--no-input` it still stores the token (exit 0). With no file, no warning.
17. `fogon stats --help` and the README contain the Haiku 5.5 note; `cost.rs` has it next to the row. (Help: binary
    test; rest: review.)
18. No output, file or error of any test contains a token value (the existing assertions of `tests/login.rs` and
    `tests/doctor_host.rs` keep passing, and the new tests use a distinctive dummy token and assert its absence).
19. `make check` green (coverage ≥ 80% of lines).

## Data model

No persisted data changes. In-memory: `CheckStatus::Skipped(String)`; the `run_doctor` orchestrator argument (connect
or skip); an owner mismatch reported by the host runtime adapter (two `u32`).

## Error cases

| Case | Result |
| --- | --- |
| `--host` and orchestrator variables unset | orchestrator skipped, host checks run, exit by host checks |
| `--host`, no `token:` line, keychain empty or unreadable | orchestrator skipped with the reason |
| `--host`, other config problem | error lines, exit 1, nothing spawned (today) |
| No `--host`, variables unset | error lines + 17b hint, exit 1 |
| `login`, file exists but does not load | warning + hint on stderr, login continues |
| `/usr/bin/id` missing, slow or odd output | no owner hint |
| Keychain platform error without a parsable code | `Failed` (today) |
| Release build with `test-credential-store` | compile error |

## Security notes (for the CISO)

Inputs and trust boundaries:

- `factory.yaml` is untrusted (a hostile clone can ship one). Item 8 makes its origin visible before the token is
  typed. Items 14 and 17 load it with placeholders: the placeholders must never reach an adapter or a request
  (criterion 7 asserts no request), and in skip mode the keychain is not read when variables are missing.
- Environment variables: only names are printed (never values), as today. `ConfigIssue` never holds a value.
- Keychain: item 14 may read the keychain of the agents' user under `--host` when the file has no `token:` line (same
  read `doctor` does today); a failure becomes a skip, never a print of anything but the fixed `CredentialError` text.
- OS keychain error text (item 11): parsed for an integer, never shown or logged; the `Debug` text includes the OS
  message, which holds no secret, and is dropped after parsing.
- `/usr/bin/id -u` (item 15): absolute path, no shell, cleared environment, null stdin/stderr, the existing timeout and
  output cap; only a `u32` is kept. If an attacker controls `/usr/bin/id` they already own the machine.
- Test keychain (item 7): structurally excluded from release builds (cfg today, compile error added), and loud when
  used.
- Secrets: the Multica token. No new place where it is read, written or printed.

## How it will be tested

- Unit (core): `run_doctor` with skip; `is_healthy` with `Skipped`; owner-hint wording.
- Unit (adapters): `refused`/`map_error` table (+ macOS real-error test); probe env filter with a non-UTF-8 name;
  owner comparison with an injected uid; `id -u` parsing.
- Binary (`fogon-cli/tests`): `login.rs` (criteria 1, 3, 4, 16), `doctor_host.rs` (7–9, 11, 14 through the binary
  where possible), `doctor.rs`/`sync.rs` (10), `stats.rs` help (17).
- Workspace test: emulator dependency check (15).
- Manual (human, optional): `sudo -u fogon -i fogon doctor --host local` on the Mac mini with no `MULTICA_*` set; a
  "Deny" in the macOS Keychain dialog during `fogon login` now says the access was denied.

## Size

One pull request, one sub-issue (this issue). Estimate of production code (tests and docs excluded):

| Item | Lines |
| --- | --- |
| 3 | ~10 (doc comments, help text) |
| 7 | ~20 |
| 8 | ~15 |
| 9 | ~5 |
| 10 | ~3 |
| 11 | ~25 |
| 14 | ~120 (recording environment, skip path in CLI, `CheckStatus::Skipped`, `run_doctor` argument) |
| 15 | ~80 (S2 ~75, S3 ~5) |
| 16 | 0 (test only) |
| 17a/b | ~60 |

**Size estimate: about 340 lines of production code**, under the 800-line guideline, so no split. The items are small,
share files (`login.rs`, `config.rs`, `doctor.rs`), and the human asked for them as one second PR.
