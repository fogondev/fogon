# FOGO-53 (part 2) design review

- Spec: `.fogon/specs/FOGO-53.md` at `bc57862` on `fogon/FOGO-53`. No contract, no ADR (none needed: no HTTP change, no new production dependency).
- Sources checked: `.fogon/reviews/FOGO-50-security.md`, `FOGO-56-security.md`, `FOGO-57-security.md`; `crates/fogon-cli/src/config.rs` (`locate`, `WithoutToken`, `load`); `crates/fogon-core/src/factory/application/load.rs` (reference namespace and token rules).

## Threat model

**Assets:** the Multica token (env var or OS keychain, per host); the agents' user account on the runtime machine; the integrity of the doctor and login output the human acts on.

**Inputs and trust boundaries:**
- `factory.yaml`: untrusted. `locate` prefers `./factory.yaml` in the current directory over `~/.fogon/factory.yaml`, so a hostile clone can supply one. The loader already escapes and truncates file text in messages, limits `${VAR}` references to the `MULTICA_*` / `FOGON_*` namespace and to the three orchestrator fields, and never accepts a literal token.
- Environment variables (names printed, values never).
- OS keychain errors (item 11), output of `/usr/bin/id -u` (item 15), and `cargo metadata` output (test only, item 16).

**Abuse cases and how the spec handles them:**

| # | Threat | Handling in the spec | OK |
|---|---|---|---|
| T1 | Hostile `./factory.yaml` points `login` at an attacker host and the user types the token there | Item 8 prints `orchestrator: <host> (from <path>)` **before** the token is read. AC 3 tests the order | yes |
| T2 | Placeholder values from the recording environment (items 14 and 17b) reach an adapter, a request or the keychain lookup under a fake host | Item 14: if any variable is recorded, no adapter, no keychain read, no request, no state read. AC 7 asserts that the emulator gets no request | yes (see N1) |
| T3 | Unloadable hostile file injects terminal escapes through the new `login` warning (17a) | It reuses the `ConfigIssue` and source error texts, which are already escaped and truncated, and contain names only, never values | yes |
| T4 | The token leaks through new output (skip reasons, hints, warnings) | Fixed texts plus variable names; `CredentialError` fixed text; AC 18 uses a distinctive dummy token and asserts that it is absent | yes |
| T5 | The plain-file test keychain ships in a release binary | `compile_error!` when `test-credential-store` is built without `debug_assertions` (same cfg as the selection), plus a stderr warning. AC 1 and 2 | yes |
| T6 | A Keychain "Deny" is reported as a generic failure; a message text fakes a code | Parse the integer after `code: ` in `Debug`; exact match on -128 / -25293; never shown. AC 6 covers -1280, -12800, 128 and `OSStatus -128` inside a message | yes (see N2) |
| T7 | Probe env scrub misses non-UTF-8 `MULTICA_*` names (FOGO-57 S3) | Byte prefix match; original `OsString` removed; pure-function test with `b"MULTICA_\xff"` | yes |
| T8 | `/usr/bin/id` subprocess abused | Absolute path, no shell, cleared env, null stdin/stderr, existing timeout and cap; only a `u32` is kept; best effort and silent | yes |
| T9 | A renamed or workspace-inherited emulator dependency reaches production (FOGO-56 N1) | `cargo metadata` resolves the real package name and kind; fixture test for the failing cases | yes |
| T10 | `echo $TOKEN \|` puts the token in shell history (FOGO-50 S3) | Help text, README, PR #27 body; AC 4 checks that no file in the repo has the pattern | yes |
| T11 | Skip turns a real misconfiguration into a green doctor | Only with `--host`; the skip is explicit in the output with the reason; a non-variable problem is still exit 1 (AC 11); without `--host`, unchanged plus a hint (AC 10) | yes |

No new place reads, writes or prints the token. Item 17c (writing the user's YAML file) is out of scope, which also avoids a new file-write path.

## Findings

- **N1 (non-blocking), item 14 / AC 7:** the spec says that in skip mode for missing variables "no keychain is read", but AC 7 only asserts that no request is sent. Add an assertion that the test keychain `calls.log` has no `get` in that case (AC 8 already checks the opposite case). Also make sure that the placeholder for `orchestrator.url` (a field that may mix text and `${VAR}`) cannot turn the skip into a URL validation error: either the placeholder is a valid URL, or the recorded-variable check runs before URL normalization.
- **N2 (non-blocking), item 11:** parse the **first** `code: ` occurrence only, anchored to the `Error { code: ` prefix of the `Debug` form, so text in the OS message that follows it is never considered.
- **N3 (non-blocking), item 8:** print the host from the parsed and normalized URL, as the token prompt does today, never the raw `url:` text. URL userinfo (`user:pass@`) must not be echoed.
- **N4 (non-blocking), item 9:** editing the body of the merged PR #27 is an outward action. The human asked for it in the issue, so it is in scope. Change only the Demo line, as the spec says.

## Verdict

Approved: zero blocking findings. The spec states how each threat is handled, and the security-relevant acceptance criteria (3, 6, 7, 10, 11, 13, 18, plus 1 and 2 for the test keychain) are present.
