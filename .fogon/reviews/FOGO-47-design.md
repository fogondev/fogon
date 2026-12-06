# FOGO-47 design review (CISO)

Gate: `design_review`. Branch `fogon/FOGO-47`, head `07f1c88`. Reviewed: `.fogon/specs/FOGO-47.md`,
`.fogon/adr/0006-os-credential-store-and-secret-prompt.md` (accepted, A + P1), the human's D39 conditions on the issue,
and the code the spec relies on (`fogon-multica` `parse_base_url`, its HTTP client, logging setup, build profiles).

**Result: approved.** Zero blocking findings; seven non-blocking findings for the developers of the sub-issues.

## Assets

- The Multica API token (the only secret): full access to the user's Multica account.
- `~/.fogon/factory.yaml` (integrity: it decides where the token is sent and what `fogon sync` creates).
- The user's repositories touched by `fogon init project`.
- The user's terminal state (echo) and the keychain's access list.

## Trust boundaries and threats

| # | Boundary / threat | How the spec handles it | Verdict |
| --- | --- | --- | --- |
| T1 | Token in process arguments, env, shell history | No `--token` flag, no env var for these commands; no-echo prompt or `--token-stdin` only; AC 9, 10 | ok |
| T2 | Token at rest in a file | Keychain only; rendered `factory.yaml` has no `token` key (asserted by test); AC 9 scans every file under `HOME` | ok |
| T3 | Token in output, errors, logs | `Secret` with redacted `Debug`; keychain library errors mapped to fixed text; messages name only the host. `keyring-core` logs through `log`, and Fogón installs no `log`/`tracing` subscriber today, so those records go nowhere | ok (see N4) |
| T4 | Token sent to the wrong host (malicious `./factory.yaml` in a cloned repo, typo) | Keychain key = normalized base URL; another URL finds no entry and sends nothing (AC 12, 13 + unit test). `parse_base_url` rejects userinfo, query, fragment, non-loopback http; `url` lowercases the host and drops default ports, so two different destinations cannot share a key. The client does not follow redirects (`redirect::Policy::none()`), so no cross-host replay | ok (see N1) |
| T5 | YAML injection through answers / `origin` URLs into `factory.yaml` | Every scalar double-quoted and escaped, re-parsed with `load_factory` before writing, round-trip property test (AC 26); names validated as `Name`, URLs by `check_repo_url` | ok |
| T6 | Untrusted local repo (`--project`) | Only `git -C <path> remote get-url origin` is run, no shell, no secret in its args/env; `get-url` triggers no hooks or fsmonitor | ok |
| T7 | Probing agent CLIs leaks their credentials | File existence and env non-emptiness only; never reads content, never runs the CLI (AC 24 with stubs that fail if executed) | ok (see N5) |
| T8 | Overwrite / clobber of user files | Plan first; keep by default; atomic temp + rename; `.bak` never overwritten; `0600`/`0700` | ok (see N2, N3) |
| T9 | Test credential store reachable in a real binary | Feature + `debug_assertions`; the release profile does not enable debug assertions; no release workflow exists yet | ok, accepted (see N6) |
| T10 | Supply chain (ADR 0006) | Four direct crates pinned with `=`, platform crates behind `cfg(target_os)`, `cargo deny` licenses/advisories/bans/sources pass, `--locked` in every `make` target | ok (see "cargo tree") |
| T11 | Linux Secret Service readable by every process of the session | Documented as the platform norm; `crypto-rust` encrypts the D-Bus session transport | accepted |
| T12 | Telemetry | Nothing sent; one boolean stored; opt-outs honored (D50) | ok |

## Decision on the test credential store (asked by the Architect)

**Accepted.** It satisfies the human's condition "the token is never written to a file": the store only exists in a
debug build with a non-default feature, it is selected by an explicit variable, and it only ever holds dummy test
tokens. In-crate tests alone would leave the binary wiring of the real token path untested, which is a worse
security trade. Conditions are in N6.

## ADR 0006 and the `cargo tree`

The resolved trees in the ADR are reviewed and acceptable: 3 small crates on macOS on top of an already-audited
`security-framework`; about 55 pure-Rust crates on Linux only (async D-Bus stack and the Secret Service session
crypto), no C library, no `sample` feature, nothing for Windows. Correction for the record: `log` 0.4.35 is already in
`Cargo.lock` on `develop`, so macOS adds 2 new crates, not 3.

The human's condition "the CISO reviews the final `cargo tree`" is completed in two steps: the resolved trees now
(this review), and the real `cargo tree -e normal` output for `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`
attached to the FOGO-50 pull request, checked at its `security_review`. There, any crate not listed in the ADR, any
direct dependency not pinned with `=`, a platform crate outside its `cfg(target_os)`, or the `sample` feature is a
blocking finding.

## Findings

All non-blocking.

- **N1 (FOGO-50): show where the URL came from before asking for the token.** `fogon login` without `--url` takes the
  URL from `./factory.yaml` when the current directory has one, so running it inside a hostile clone asks for the
  token "for" an attacker's host (for example `multica.example.com.evil.io`). Expected: print `orchestrator: <host>
  (from <path of factory.yaml>)` before the prompt, and the same path in `doctor`. A one-line test.
- **N2 (FOGO-49): do not follow symlinks in `fogon init project`.** A cloned repo can ship `.gitignore` or `.github`
  as symlinks pointing outside the repo, so "append to `.gitignore`" or "create `.github/workflows/security.yml`"
  would write elsewhere in the user's home (for example appending lines to `~/.bashrc`). Expected: check every target
  and its parent directories with `symlink_metadata`; a symlink is shown as `skip (symlink)` and never written
  through. Add it to AC 29.
- **N3 (FOGO-51): create files with the final mode, never chmod afterwards.** Open the temporary file with
  `create_new` and `OpenOptionsExt::mode(0o600)`, and create `~/.fogon` with `DirBuilderExt::mode(0o700)`. If
  `~/.fogon` already exists and is group- or world-writable, or is a symlink, print a warning (do not change it).
- **N4 (FOGO-50): keep `keyring-core`'s logging silent.** Fogón installs no logger today. If a `log` or `tracing`
  subscriber with the `log` bridge is ever added, the `keyring*` targets must be filtered out. Add one line to
  `fogon-keyring`'s crate docs saying so.
- **N5 (FOGO-52): extend the leak test to the agent CLI credentials.** The probe reads `CLAUDE_CODE_OAUTH_TOKEN` only
  for non-emptiness: AC 24 should set it to a distinctive value and assert it appears in no output and no file, as
  AC 9 does for the Multica token.
- **N6 (FOGO-50): fence the test store.** `test-credential-store` must never be in `default` features; the binary
  prints a warning to stderr on every run where `FOGON_TEST_CREDENTIAL_STORE` selected it; and a test asserts that a
  release-profile build ignores the variable (or a `compile_error!` guard if the feature is ever combined with
  `not(debug_assertions)` is acceptable instead). Any future release workflow must not build with `--all-features`.
- **N7 (FOGO-50, hygiene): terminal echo on Ctrl-C and `--token-stdin` docs.** `rpassword` restores echo when it
  returns but does not handle `SIGINT`; the spec's "terminal echo restored" on Ctrl-C needs to be verified by hand in
  the Demo (and, if it fails, documented with `stty echo` until handled). The help text of `--token-stdin` should
  suggest reading from a file or a password manager (`fogon login --token-stdin < file`), not `echo <token> |`, which
  lands in shell history.

## Out of scope, noted for later

- Pre-existing: a `./factory.yaml` in the current directory can name any environment variable as
  `orchestrator.token: ${VAR}` together with any https URL, and that variable's value is sent as the bearer token.
  The keychain path of this spec does not have this problem (T4). Worth a separate issue: restrict the variable name
  (for example to `MULTICA_*`/`FOGON_*`) or print the config path in every command.
- macOS prompt fatigue: while binaries are unsigned, users are trained to click "Always Allow" on every upgrade.
  Signing releases removes it.
