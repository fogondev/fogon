# FOGO-39 security review (CISO)

Pull request: https://github.com/fogondev/fogon/pull/24 (`fogon/FOGO-39` -> `develop`), code commit `fe278ba`,
head `14a7308` (adds only the integration report).
Threat model: `.fogon/reviews/FOGO-31-design.md` (rounds 1 and 2); earlier parts: `FOGO-37-security.md`,
`FOGO-38-security.md`.
Result: **approved**, 0 blocking findings, 2 non-blocking.

## Scanners (CI, `security` workflow, run 47622935659, head `14a7308`)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 145997884258 | success |
| semgrep (`p/default`) | 145997884272 | success (334 rules, 0 findings) |
| trivy | 145997883887 | success |

No high or critical result to explain. The diff adds no dependency: `Cargo.toml` and `Cargo.lock` are unchanged, and
`fogon-multica-emulator` is still only a dev-dependency of `fogon-cli` (AC 20).

## Scope of the change

Test code (`crates/fogon-cli/tests/sync.rs`, `doctor.rs`) plus about 40 lines in the emulator: `Emulator::with_state`,
`State::token`, `State::reseed` and `IdGenerator::reserve`. No shipped binary changes, so no command's output changes.

## Checked against the threat model

- **Token (AC 13, 19, 21)**: `with_state` gives the closure the redacted dump, so test code never sees the token, and
  it writes the real token back after the closure runs, so a test can't change or remove it. `dump` still redacts it
  (tested: `state()["token"] == "<redacted>"` after `with_state`). The AC 21 assertions in `World::fogon`
  (token in neither stream, never in the state file) are kept.
- **Re-validation**: the changed state goes through `Seed::from_json`, the same validator as the seed file, before it
  replaces anything. A bad state panics before `reseed`, so the old state stays as it was (tested with
  `should_panic`). The panic message prints only the validation errors (path and rule). The seed validator never puts the token in them,
  and `seed.rs` has a test for that.
- **Lock and panics**: `with_state` holds the state lock for the whole edit, so a request can't see a half-applied
  change. If the closure or the validator panics, the poisoned lock is recovered by `http::lock`
  (`PoisonError::into_inner`). The state is untouched then, because the closure only edits a copy.
- **IDs (AC 12)**: `reseed` reserves every UUID in the new document and keeps the ones already generated, so a new
  ID can't collide with a seeded or earlier one.
- **No real Multica**: every `fogon` call in `sync.rs` and the healthy `doctor.rs` cases sets `MULTICA_URL`,
  `MULTICA_API_TOKEN` and `MULTICA_WORKSPACE` to the emulator explicitly and passes `--state` (sync) or a temporary
  workspace (doctor). The emulator binds only to loopback (AC 2).
- **Stricter tests**: `World::fogon` now asserts after every command that the emulator logged no request outside the
  contract. That is an assertion the old `Sim` (404 on anything unknown) did not have.
- **Out of scope respected**: `crates/fogon-multica/tests/` (canned fixtures, fault server) is unchanged. The fault
  cases in `doctor.rs` still use `support::Server`.
- **Lint exception**: `#[allow(clippy::panic)]` on `with_state` only, with the reason in a comment and in the PR. The
  spec asks for the panic, and the function is in a crate that is never shipped (AC 20; `publish = false` comes from the workspace).

## Blocking findings

None.

## Non-blocking findings

- **N1, `env_clear` in the CLI tests**: `World::fogon` in `sync.rs` and `fogon_in` in `doctor.rs` set the three
  `MULTICA_*` variables but don't clear the rest of the environment. That doesn't change with this PR, and explicit
  values override the host's, so it isn't exploitable today. If `fogon` ever reads a new variable (for example a
  `FOGON_*` override), these tests would pick up the host's value. Consider `env_clear()` plus an allowlist, as the
  end-to-end test already does.
- **N2, integration report accuracy**: `.fogon/reviews/FOGO-39-integration.md` says every check passes, but the
  commit that added it started a new CI run, which was still pending when this review began. I based my verdict on
  run 47622935659 at head `14a7308`, not on that report. Process note for DevOps: name the run id and commit that a
  "checks pass" line refers to.
