# FOGO-28 security review: `fogon permissions install` and `check`

PR #12 (`fogon/FOGO-28` → `develop`), head `033d527`. Code reviewed at `275fe81` (`033d527` only adds the
integration report). Threat model: `.fogon/reviews/FOGO-26-design.md` and spec `.fogon/specs/FOGO-26.md`
(decisions 2, 3, 5, 6; S10, S11; AC 8–14).

## Verdict

**Approved.** Zero blocking findings, and no high or critical scanner results. Five non-blocking findings are listed below.

## Scanners

| Scanner | Local run | CI on PR #12, head `033d527` (`security.yml`) |
| --- | --- | --- |
| `semgrep scan --config p/default` | Not run: `semgrep` is not installed on the agent host (`command not found`) | pass |
| `gitleaks detect` | Not run: not installed on the agent host | pass |
| `trivy fs .` | Not run: not installed on the agent host | pass |

The feature builds no image, so `trivy image` does not apply. CI uses the same rulesets, so this report relies on its
results (see N3).

## Threat model applied to the diff

| Threat (design review) | Control in the code | Result |
| --- | --- | --- |
| Shell injection through the hook command | `plain_path` (`install/mod.rs:37`): absolute, bytes in `[A-Za-z0-9/._-]`, no empty, `.` or `..` component; checked for `--dir` and `--guard` before any write; tests include `;id`, a space and a quote | OK |
| Agent-replaceable guard (S10) | `guard_problem` (`mod.rs:66`): the guard is a regular file, and it and every ancestor are not owned by the installing uid, not `o+w`, and not `g+w` unless `--allow-group-writable-guard`. The guard path must be canonical (`mod.rs:249`), so no symlink in the path | OK |
| Arbitrary or dangerous stack commands (S11) | `StackCommands::parse`: name regex, forbidden commands, shells, `doas`, `fogon`; runs before the pack and any write. It is stricter than the spec (it rejects `_`) | OK (see N5) |
| Writes through symlinks / swapped paths | `preflight` uses `symlink_metadata` on every dir, file and the manifest; temp file uses `create_new` (`O_EXCL`, does not follow a planted symlink); `rename` replaces the link itself | OK |
| Half-written policy read by the guard | temp file + `sync_all` + `rename` in the same directory | OK |
| Token exposure | Token files are only `chmod`ed by `restrict` (never opened); errors print paths and `io::Error`, never content; tests confirm content and `0600` | OK |
| Permission widening | dirs `0700`, files `0600`, `restrict` removes `go` bits recursively without following symlinks | OK |
| Privilege / process spawning (AC 14) | No `std::process`, no `Command`, no `sudo`, no `libc`; source-scan test; `#![forbid(unsafe_code)]` kept | OK |
| Refusal leaves state behind | a `--dir` created for the uid probe is removed on guard refusal; all other validation runs before it is created | OK |
| New dependencies | none external; `fogon-core` moves from dev to normal dependency of the adapter (allowed by D42) | OK |
| Unbounded reads | manifest and generated files are read with a 64 KiB bound | OK |

## Findings

### Non-blocking

- **N1. `check` trusts the agent-owned manifest's inputs.** `install/mod.rs:314` builds the stack list with
  `StackCommands::new` (no validation), and `check` does not re-apply the canonical-path rule to the recorded guard
  (`mod.rs:325`). If `permissions.json` and `policy.json` both get `"bash"` or `"fogon"` as a stack command, `check`
  still prints `ok`, although `install` could never have produced that. This falls under the residual risk the spec
  accepts (the agent owns its permission files, design N1), so it is not exploitable beyond that risk. It does weaken
  the drift report. Fix: in `recorded_options`, validate with `StackCommands::parse` and report a failure as
  `manifest: <why>`. Also report a recorded guard that is not canonical.
- **N2. The installing uid is taken from the owner of `--dir`** (`mod.rs:270`). When `--dir` already exists and
  belongs to another user, the S10 comparison uses the wrong uid. A guard owned by the installing user could then pass,
  if that user can also write into the foreign `--dir`. Fix (hardening): take the uid from a probe file the installer
  creates and removes in `--dir`, or refuse a `--dir` whose owner differs from the owner of `$HOME`.
- **N3. The scanners are still missing on the agent host** (carried over from FOGO-27 N1). Fix: DevOps or the human
  installs `semgrep`, `gitleaks` and `trivy`, or the role uses CI's pinned images.
- **N4. CI `test` and `coverage` are red on head `033d527`.** The failing test is
  `guard_parity::a_one_mebibyte_command_is_decided_in_under_a_second` (FOGO-27 AC 6). It took 1.187 s on the runner,
  against a 1 s budget in a debug build. The same jobs passed on `275fe81`, and the new commit only adds a Markdown
  file, so the test is timing-sensitive, not broken by this diff. It is not a security issue, but the merge gate is
  red. Fix: rerun the job. If it keeps failing, the Developer or DevOps makes the test robust, for example by timing
  only the decision.
- **N5. Hygiene.** The `o+w` and `g+w` refusals are covered only by unit tests of `guard_problem`, not through
  `install`. The PR explains why: an end-to-end test needs a file owned by another user. `StackCommands::parse`
  rejects `_` while the spec's regex allows it; this is stricter, but spec decision 2 should be updated to match.

## Reflection

The installer had little attack surface: path charset, symlinks and atomic writes all closely follow the reviewed
spec. The one design gap that showed up is the trust `check` puts in its own manifest (N1). Next time, at design
review, ask "which inputs does the drift check take from the thing it is checking?"
