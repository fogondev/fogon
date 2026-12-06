# FOGO-53 (part 2) security review

- PR #41 (`fogon/FOGO-53` -> `develop`), reviewed at `d81c28d` (code at `43f4db7`).
- Threat model: `.fogon/reviews/FOGO-53-design.md` (T1–T11, notes N1–N4).
- Part 1's report is `.fogon/reviews/FOGO-53-security.md` (PR #30).

## Scanner results (CI `security` workflow, run 47663640924, head `d81c28d8`)

| Scanner | Outcome |
|---|---|
| gitleaks | pass |
| semgrep (`p/default`) | pass |
| trivy | pass |

No high or critical result. The other required checks (architecture, coverage, deny, lint, test) also pass on the same head.

## Manual review against the threat model

- **T1 / N3, item 8:** `announce` prints `orchestrator: <host> [(from <path>)]` before `read_token`. `host` is `destination_of(normalize_base_url(..))`, so the raw `url:` text and its userinfo are never printed. The old post-token line is gone. OK.
- **T2 / N1, item 14:** `Recording::with_placeholders` is used only by `load_for_host`. When any variable is recorded, `doctor` returns `Attempt::Skip` before `connect_or_skip`, so no adapter, no keychain read, no request, and `DoctorState::Missing` (no state read). The placeholder never reaches `normalize_base_url`, because the skip is decided first. Host checks use only the runtime and roles, not the orchestrator settings. `tests/doctor_host.rs` asserts no new request **and** no new keychain `calls.log` entry. OK.
- **T3, item 17a/b:** the new `login` warning and the `config::load` hint print the existing `ConfigIssue` and source error texts (escaped and truncated by the loader), the path, and fixed text. The hint is triggered by the recorder, not by matching the error text. Recorded names are only ever `MULTICA_*` / `FOGON_*` (the loader rejects other names before asking the environment). No value is kept. OK.
- **T4:** skip reasons are fixed text, variable names, the host, or `TokenError::Unreadable`'s fixed `CredentialError` text. The new tests use a dummy token and assert that it is absent. OK.
- **T5, item 7:** `compile_error!` under `all(feature = "test-credential-store", not(debug_assertions))`, the exact complement of the selection cfg. DevOps confirmed that the release build fails. The warning is printed on stderr when the test store is selected. OK.
- **T6 / N2, item 11:** `refused` parses only the first `Error { code: ` prefix, takes an optional leading `-` and digits, and accepts only `-128` or `-25293` as `i32`. Overflow, a lone `-`, other codes and a code inside the message text are all `Failed` (unit table). The text is never shown. The macOS test with a real `security_framework` error passes on the Developer's Mac. The dev-dependency `security-framework = "=3.7.0"` is macOS-only, already in `Cargo.lock`, and adds no production dependency. OK.
- **T7, item 15 S3:** `fogon_variables` matches byte prefixes and returns the original `OsString` for `env_remove`. A unit test covers `MULTICA_\xff`, plus near-misses `XMULTICA_X` and `multica_x`. OK.
- **T8, item 15 S2:** `/usr/bin/id -u` is an absolute path, run through `probe::run` with the new `ChildEnv::Empty` (`env_clear`), the existing timeout and cap, exit 0 only, first sanitized line parsed as `u32`, cached once (`OnceLock`). The owner comes from `symlink_metadata` (it does not follow a link). The hint goes through `safe()` for the dir, and only adds a note. OK.
- **T9, item 16:** `cargo metadata` based test with fixtures for a rename, `workspace = true` and a build dependency. Test-only. OK.
- **T10, item 9:** the `--token-stdin` help no longer suggests `echo`. `git grep` finds the `echo ... | fogon login` pattern only where `FOGO-50-security.md` and the FOGO-53 spec quote it as the thing to avoid. That is acceptable: those are review documents, not instructions. The PR #27 body edit (N4) was reported by the Developer. I did not re-read it, because the agent policy blocks that command.
- **T11:** `is_healthy` treats only `Failed` as unhealthy, and a unit test checks that a failure next to a skip is still unhealthy. A skip happens only with `--host`. Without `--host`, the behavior is unchanged plus the hint. OK.
- No secrets in the diff, no new production dependency, no gate config changed (`[[test]] required-features` in `fogon-cli/Cargo.toml` is test wiring, not a gate).

## Findings

- **N1 (non-blocking), `crates/fogon-cli/src/store.rs`:** the test-keychain warning prints `FOGON_TEST_CREDENTIAL_STORE` with `to_string_lossy`, without escaping. It is debug-build only and the value is chosen by the test runner, so it carries no risk. If this output path is reused, pass it through the same sanitizer as the other paths.

## Verdict

Approved: zero blocking findings, all three scanners pass on the head commit, and design notes N1–N3 are implemented and tested.
