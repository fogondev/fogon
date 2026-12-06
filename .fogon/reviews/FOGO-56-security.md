# FOGO-56 security review (CISO), round 1

PR #32 (`fogon/FOGO-56` → `develop`), head `3c0898c`. Threat model: `.fogon/reviews/FOGO-54-design.md` (Part B),
spec `.fogon/specs/FOGO-54.md` decisions 8–9, AC 10–16.

**Verdict: approved (0 blocking, 1 non-blocking).**

## Scanner results (CI, `security` workflow, run 47638051784 on `3c0898c`)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 146045724823 | pass |
| semgrep (`p/default`) | 146045724627 | pass |
| trivy | 146045724817 | pass |

No high or critical result to explain.

## Review against the threat model

- **Emulator never shipped (AC 16, design "abuse cases")**: own crate, `publish = false` from the workspace, no
  workspace dependency, production deps `serde`/`serde_json` only (already in the workspace; no new dependency for
  D39). No crate lists it as a dependency. The CI has no release workflow that bundles binaries. Handled.
- **Credential exposure (AC 14)**: the log line holds `args`, `CLAUDE_CONFIG_DIR`, a boolean for
  `CLAUDE_CODE_OAUTH_TOKEN` and the rule index; no other variable value is written anywhere. Env conditions may
  compare against any variable, but only the match result is used, never logged. The canary test
  (`sk-secret-value`) covers it. Handled.
- **Writes only to `log`**: one append-only `OpenOptions` on the absolute `log` path; relative paths rejected (exit
  98). No stdin read, no network, no other file I/O besides reading the script. Handled.
- **Resource bounds**: `sleep_ms` capped at 60000, `exit` 0–255, `deny_unknown_fields` on every struct, empty env
  conditions rejected. Handled.
- **Error messages**: stderr shows the script path (developer-set) and the `io::ErrorKind`, not file content; the
  no-rule message shows the args as JSON (no env values). Acceptable for a dev tool.
- **Injection**: no shell, no process spawn, no format strings from script data. Not applicable.
- Design findings D1–D5 target Part C (FOGO-57); D5 states the emulator needs no change. Nothing to check here.

## Blocking findings

None.

## Non-blocking findings

### N1: the AC 16 manifest test has blind spots

- **Where**: `crates/fogon-provider-emulator/tests/binary.rs` › `is_not_a_normal_dependency_of_any_crate`.
- **Issue**: it scans only `crates/*/Cargo.toml` for lines starting with `fogon-provider-emulator`. A renamed
  dependency (`emu = { package = "fogon-provider-emulator", ... }`) or an entry in the root `Cargo.toml`
  (`[workspace.dependencies]`) would pass unnoticed.
- **Fix (when convenient)**: also match `package = "fogon-provider-emulator"`, or replace the scan with
  `cargo tree -e normal -p fogon-cli` (and the other shipped binaries) asserting the emulator is absent, as AC 16
  first suggests.
