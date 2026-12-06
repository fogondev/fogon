# FOGO-47 security review (CISO)

Gate: `security_review`. FOGO-47 is the umbrella of the onboarding work and has no pull request of its own. Its code is
already on `develop` through four sub-issues, each one approved at its own `security_review`:

| Sub-issue | PR | Security review | Result |
| --- | --- | --- | --- |
| FOGO-50 login/logout, keychain | #27 | `.fogon/reviews/FOGO-50-security.md` | approved (2 rounds) |
| FOGO-49 `init project` | #28 | `.fogon/reviews/FOGO-49-security.md` | approved (round 2, after N2 was fixed) |
| FOGO-51 `init` writes `factory.yaml` | #40 | `.fogon/reviews/FOGO-51-security.md` | approved (2 rounds) |
| FOGO-52 CLI detection, projects | #46 | `.fogon/reviews/FOGO-52-security.md` | rejected once (B1, credential in `origin` printed), then approved |

This review checks the integrated result on `develop` (head `fb3099e`) against the design threat model
(`.fogon/reviews/FOGO-47-design.md`) and the closure of every design finding (N1-N7).

**Result: approved.** Zero blocking findings; two non-blocking residuals (R1, R2).

## Scanners (CI, `security` workflow on `develop`)

Run `47682361343`, head `fb3099e`, conclusion `success`:

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146186127128 | success |
| semgrep (`p/default`) | 146186127452 | success |
| trivy | 146186127372 | success |

The `ci` run `47682361387` on the same head is green. No high or critical result to explain.

## Design findings: closure

| Design finding | Where it was fixed | Verified on `develop` |
| --- | --- | --- |
| N1 config path before the token prompt | FOGO-53 | `crates/fogon-cli/src/login.rs:278` prints `orchestrator: <host> (from <path>)` |
| N2 `init project` does not follow symlinks | FOGO-49 round 2 | `Files::is_symlink`, `SkipSymlink`, binary tests (FOGO-49 review) |
| N3 modes at creation | FOGO-51 | `DirBuilder::mode(0o700)`, `create_new` + `mode(0o600)` in `crates/fogon-cli/src/init.rs`. Its second part (warn on a loose existing `~/.fogon`) is open: R1 |
| N4 `keyring*` logging | FOGO-53 | `crates/fogon-keyring/src/lib.rs` crate docs; still no logger installed |
| N5 agent CLI token leak test | FOGO-52 re-review 1 | distinctive `CLAUDE_CODE_OAUTH_TOKEN`, absent from output and files |
| N6 test store fences | FOGO-50 + FOGO-53 | `compile_error!` on `test-credential-store` without `debug_assertions` (`crates/fogon-cli/src/store.rs:9`); stderr warning whenever the test store is selected; not a default feature |
| N7 `--token-stdin` guidance | FOGO-53 | help text suggests `< token-file` or a password manager, never `echo`. Echo after Ctrl-C: for the human's manual run |
| FOGO-50 S5 exact OSStatus | FOGO-53 | `refused` parses the first `code:` exactly; tests for `-1280`, `-12800`, codes in message text |

Human conditions of ADR 0006 (exact pins, `cfg(target_os)`, real `cargo tree` reviewed, `${VAR}` path intact, token
never in a file or log): verified at FOGO-50's review. The merges since then add no dependency.

## Residual findings (non-blocking)

- **R1 (FOGO-51 S1, open):** `write_factory` uses an existing `~/.fogon` as is. It gives no warning when the directory
  is a symlink or group/world-writable, where another local user could replace `factory.yaml` and redirect the token.
  The FOGO-51 review recorded it as deferred to FOGO-53, but it was not in FOGO-53's scope, and FOGO-53 is `done`.
  Expected: `symlink_metadata` on the directory and one `warning:` line on stderr, with a test using a `0777`
  directory. Needs a follow-up issue.
- **R2 (FOGO-51 S2, open):** `write_factory` checks that the `.bak` name is free and then `rename`s over it. A backup
  created in between would be overwritten. The window is tiny and the directory is the user's own. Use `hard_link`,
  which fails if the target exists, in the same follow-up.

Recorded hygiene from the sub-issue reviews still stands and is unchanged: `git`/`hostname` found through `PATH`
(FOGO-51 S4, FOGO-52 S2), server text printed without control-character filtering (FOGO-51 S3), the `redact_userinfo`
edge case with `?`/`#` in userinfo (FOGO-52 S4), SSH aliases (FOGO-52 S5).

## For the human

- Manual macOS run with the real Keychain (spec criterion 32): the "Always Allow" prompt, the entry in Keychain
  Access with the value hidden, and terminal echo after Ctrl-C at the token prompt.
- Pre-existing, outside this work: a `./factory.yaml` can name any `${VAR}` as the token and send it to any https URL.
  The keychain path does not have this problem.
