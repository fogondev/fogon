# FOGO-32 security review: Fogón attribution in the generated settings (D49)

PR #13 (`fogon/FOGO-32` → `develop`), head `2d0f0da` (code at `f9e1560`; `2d0f0da` only adds the integration
report). No design review ran for this sub-issue, so the review uses the issue's goals and the FOGO-26 threat model
(`.fogon/reviews/FOGO-26-design.md`, `.fogon/reviews/FOGO-28-security.md`).

## Verdict

**Approved.** There are no blocking findings and no high or critical scanner results. Four non-blocking findings are
listed below.

## Scanners

| Scanner | Local run | CI on PR #13, head `2d0f0da` |
| --- | --- | --- |
| `semgrep scan --config p/default` | Not run: `command not found` on the agent host | pass |
| `gitleaks detect` | Not run: `command not found` on the agent host | pass |
| `trivy fs .` | Not run: `command not found` on the agent host | pass |

The feature builds no image, so `trivy image` does not apply. This report relies on CI, which uses the same rulesets
(see N4).

## Threat model applied to the diff

| Threat | Control in the code | Result |
| --- | --- | --- |
| A factory file attributes work to someone else | The texts are `&'static str` constants in the adapter (`install/render.rs`, `FOGON_ATTRIBUTION`). The YAML key is `Option<bool>`, and a string value is rejected (`fogon-yaml/tests/contract.rs`) | OK |
| "Off" still leaks attribution | The field is `Option<Attribution>` with `skip_serializing_if`, so it is absent when off. Tests assert that no `attribution`, `fogondev-agent` or `fogon.dev` text appears | OK |
| The attribution change weakens the guard settings | Only a sibling `attribution` key is added. `permissions.deny` and `hooks` are unchanged, and the existing install tests still pass | OK |
| A typo silently changes the setting | A factory file that exists but fails to load makes `install` fail (`fogon-cli/src/permissions.rs`, `attribution_setting`) | OK (fail closed) |
| Secret exposure from loading the factory file | It reuses `config::load`, whose errors name fields and never show values (existing tests). The token is resolved but never printed or sent: `connect` is not called | OK |
| Drift check trusts the manifest | `check` takes `attribution` from the agent-owned `permissions.json`. Tampering can only turn attribution off, which is within the residual risk FOGO-26 accepts (design N1, FOGO-28 N1). Old manifests default to `false`, which matches what those installs wrote | OK |
| New dependencies | None | OK |
| Commits rewritten after the fact | Not done: it only uses Claude Code's own `attribution.commit` / `attribution.pr` setting | OK |

## Findings

### Non-blocking

- **N1. `install` now needs the factory's secrets in the environment.** `attribution_setting` runs the full
  `config::load`, which resolves `${MULTICA_API_TOKEN}` and other variables just to read one boolean. If install runs
  from a directory holding `factory.yaml` without those variables set, it fails, so the human may be tempted to export
  the token in a shell where it isn't otherwise needed. Fix (hygiene): read only the `attribution` key, or document
  `--config` / the variables in the `permissions install` help.
- **N2. The default `./factory.yaml` is taken from the current directory.** If install runs inside an untrusted
  checkout, that checkout's file decides attribution. The impact is limited to turning attribution off (the text is
  fixed), so this is acceptable. Consider printing which file was read and the resulting choice.
- **N3. The Claude Code version that introduced `attribution` is not stated.** The issue asks for it, and the
  developer and DevOps both flagged it. This has no security impact, but the PR description should name the version
  before merge (the human or the Developer can check it against the Claude Code changelog).
- **N4. The scanners are still missing on the agent host** (carried over from FOGO-27 N1 and FOGO-28 N3). Fix:
  install `semgrep`, `gitleaks` and `trivy`, or let the role use CI's pinned images.

Also noted: when this review was written, CI `coverage` was still pending. All other checks were green.

## Round 2: credit for Fogón and Claude (`004a1ee`, head `fa747d2`)

The human asked for this change: the attribution texts replace Claude Code's default instead of adding to it, so
Claude's credit is now repeated in the fixed texts.

- The diff since round 1 changes only the two `&'static str` constants in `install/render.rs`, the tests that assert
  them, the README and `factory.example.yaml`. No logic, input handling, dependency or permission change.
- `commit` now holds two trailers separated by `\n`. The value is a JSON string serialized by `serde_json`, so the
  newline is escaped and cannot break the settings file. The text is still fixed and not taken from `factory.yaml`.
- `attribution: false` is unchanged: no `attribution` key is written, so Claude Code falls back to its own default
  attribution. The off test still asserts that no Fogón text appears.
- N3 is closed: the PR description now says that `attribution` replaces `includeCoAuthoredBy` since Claude Code
  v2.0.62 (agents run 2.1.337).
- N1, N2 and N4 stay open as non-blocking findings. The human deferred them.
- Scanners: still not installed on the agent host (N4). On CI for code commit `004a1ee`, the `security` workflow
  (semgrep, gitleaks, trivy) and the `ci` workflow both succeeded. On head `fa747d2`, which only adds the integration
  report, gitleaks and trivy pass and the other checks were still running when this was written.

Verdict for round 2: **approved**, with zero blocking findings.

## Reflection

The attack surface was small. The only lever an attacker has is the factory file, and it can carry only a boolean.
That is the right design: a fixed text plus a typed on/off switch. The side effect worth watching is that a new reader
of `factory.yaml` (here `permissions install`) inherits the loader's requirement for secret variables (N1). Next time,
when a command starts reading the factory file, check which secrets that pulls into the command's environment.
