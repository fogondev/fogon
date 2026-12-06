# FOGO-50 security review (CISO)

Gate: `security_review`. PR #27 (`fogon/FOGO-50` → `develop`), head `e45eb19`. Reviewed against the FOGO-47 threat
model (`.fogon/reviews/FOGO-47-design.md` on `fogon/FOGO-47`), the spec sections in scope, ADR 0006 and the human's
D39 conditions.

**Result: approved.** Zero blocking findings; five non-blocking findings.

## Scanners (CI, `security` workflow, run 47631183811, head `e45eb19`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146023860348 | success, no findings |
| semgrep (`p/default`) | 146023860558 | success, no findings |
| trivy | 146023860612 | success, no findings |

Also green on the same head: `deny` (licenses, advisories, bans, sources) and `architecture`. `lint`, `test` and
`coverage` were still running at review time; DevOps reported them green at the integration gate, and they are
not security evidence.

## Human conditions (D39 / ADR 0006)

| Condition | Evidence | Verdict |
| --- | --- | --- |
| Exact versions | `Cargo.toml`: `keyring-core = "=1.1.0"`, `apple-native-keyring-store = "=1.0.3"`, `zbus-secret-service-keyring-store = "=1.0.1"`, `rpassword = "=7.5.5"`; features as in the ADR, no `sample` | ok |
| Platform crates only behind `cfg(target_os)` | `crates/fogon-keyring/Cargo.toml`: macOS and Linux store crates under `[target.'cfg(target_os = ...)'.dependencies]`; only `keyring-core` is unconditional | ok |
| Final `cargo tree` reviewed | Four attachments on FOGO-50 (`fogon-keyring` and `fogon-cli`, `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`). macOS adds `apple-native-keyring-store`, `keyring-core` on top of the already-audited `security-framework`; Linux adds the D-Bus/Secret Service stack listed in the ADR; `rpassword` → `rtoolbox`, `libc`. No crate outside the ADR in either tree, no `sample` feature. Cross-checked against the 61 new `Cargo.lock` entries: all are in the ADR except `hermit-abi` (via `polling`, Hermit OS only) and `memoffset` (via `uds_windows`, Windows only), which compile on neither target | ok |
| The `${VAR}` path keeps working | `resolve_token`: `Environment` wins and the store is never read (unit test + `a_variable_in_the_file_wins_and_the_keychain_is_not_read`) | ok |
| Token never in a file or logs | `Secret` end to end; keychain errors mapped to three fixed texts and the library error dropped (`map_error`, tested with a distinctive secret inside `BadEncoding`/`Invalid`); every binary test asserts the token is in no stdout, no stderr and no file under `HOME`; no logger installed | ok |

## Threat model, checked in the code

| # | Threat | Code | Verdict |
| --- | --- | --- | --- |
| T1 | Token in argv/env/history | No `--token` (test `no_help_lists_a_token_option`); prompt via `rpassword` or one line of stdin; no env var read for the token by `login` | ok |
| T2 | Token at rest in a file | Only the keychain. The test store writes files, but only under `cfg(all(feature = "test-credential-store", debug_assertions))` | ok |
| T3 | Token in output/errors | `CredentialError`/`TokenError` carry no value; `describe` names fields, never values | ok |
| T4 | Token sent to a wrong host | Key = `normalize_base_url` (same `parse_base_url` as the adapter); `resolve_token` looks up only the entry of the file's URL (unit test `the_token_of_another_host_is_never_handed_over`); `login` shows the host in the prompt and prints it before the first request | ok |
| T9 | Test store in a real binary | Structural `cfg` gate; not in `default` features; the `login` test target requires the feature | ok (see S1) |
| — | New `~/.fogon/factory.yaml` fallback | `./factory.yaml` still wins when present; the keychain binding (T4) holds whichever file is used; `doctor` prints the path | ok |

## Findings

All non-blocking. Owner: Developer (follow-up issue or a later sub-issue of FOGO-47).

- **S1 (design N6, not done): fence of the test store.** `store::open` selects the directory store silently, and
  there is no test that a release build ignores `FOGON_TEST_CREDENTIAL_STORE`. The `cfg(debug_assertions)` gate is
  structural, so this is not exploitable today. Expected: one `eprintln!` warning when the test store is selected,
  and either a release-profile test or a `compile_error!` guard. Any future release workflow must not build with
  `--all-features`.
- **S2 (design N1, partly done): show where the URL came from before the token prompt.** The prompt names the host
  (spec met), but not the `factory.yaml` it was read from, so running `fogon login` inside a hostile clone still
  needs the user to spot a look-alike host. Expected: `orchestrator: <host> (from <path>)` before the prompt when
  the URL comes from a file, as `doctor` already does (`crates/fogon-cli/src/login.rs`, `login`).
- **S3 (design N7): `--token-stdin` guidance and Ctrl-C echo.** The help text says only "Read the token from one
  line of standard input", and the PR Demo shows `echo $TOKEN | fogon login ...`, the pattern that leaves a literal
  token in shell history. Expected: help and docs suggest `fogon login --token-stdin < file` or a password manager.
  Terminal echo after Ctrl-C at the prompt is not verified; it belongs in the human's manual macOS run (spec
  criterion 32).
- **S4 (design N4): keep `keyring-core` logging silent.** Missing one line in `fogon-keyring`'s crate docs: if a
  `log`/`tracing` subscriber is ever installed, filter out the `keyring*` targets.
- **S5 (hygiene): `refused()` matches substrings.** `text.contains("-128")` also matches codes such as `-1280x`.
  Impact is only a different fixed message (`Denied` vs `Failed`); match the exact OSStatus instead.

## Still pending, outside this gate

- The manual macOS run with the real Keychain entry (spec criterion 32): the human.
- Pre-existing (from the design review): a `./factory.yaml` can name any `${VAR}` as the token and send it to any
  https URL. Not introduced by this PR; worth its own issue.

## Re-review, run 2 (head `44b23af`)

The human's manual run found a stdin deadlock in `fogon login`; the Developer fixed it (`337642f`) and merged
`develop` (`8fc9be0`). Delta reviewed since `e45eb19`.

**Result: approved.** No new findings; S1–S5 above still stand as non-blocking.

Scanners (CI, `security` workflow, run 47657869354, head `44b23af`): gitleaks job 146108378851 success, semgrep
(`p/default`) job 146108379085 success, trivy job 146108379171 success. `deny`, `architecture` and `lint` green on the
same head; `test` and `coverage` were still running.

- **Deadlock fix (`crates/fogon-cli/src/login.rs`).** `stdin_line` takes the stdin lock only for one read; `Terminal`
  and `--token-stdin` both use it. Std's `Stdin` keeps one shared buffer, so per-call locking loses no input. The
  token path is unchanged otherwise: still `Secret`, still no `--token` flag (`LoginArgs` is now a clap `Args`
  struct with the same four options).
- **Pty regression test.** Runs the real binary under `script` with the transcript sent to `/dev/null`, and asserts
  the token is not echoed and is stored. This is the first real-terminal evidence that the prompt does not echo.
- **Merge from `develop`.** Dependencies identical to the first review (same `=` pins, same `cfg(target_os)`, same
  61 new `Cargo.lock` entries); `fogon-keyring`, the test store and `resolve_token` untouched. Every
  `config::connect` caller (`doctor`, `sync`, `stats`) passes the keychain; `doctor` still prints the host and the
  `credentials:` line before any request.
- Still for the human: repeat the manual macOS Keychain run (criterion 32), including echo after Ctrl-C (S3).
