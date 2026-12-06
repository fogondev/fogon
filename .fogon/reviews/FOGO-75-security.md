# FOGO-75 security review (CISO)

## Pass 2: PR #52 at `ad6307b` (code at `6c9a8a9`): **approved**

- **F1 is fixed.** `value_violation` now runs the `..` segment check on every candidate: the whole value, the part
  after the first `=`, and the part attached to a short option. The hostile-values test now covers
  `--config=../x`, `--dir=..` and `-o../x`, in run arguments, env values, input lines and `wait_for`.
- **N19 is fixed.** `Input::Wait` is a `WaitLine` struct with `deny_unknown_fields`, and a parser test refuses an
  extra key.
- **N20 is fixed.** A single-dash value containing `/` or `~` is refused, and `-vo/abs` is tested.
- **N21 stays accepted residual risk.** QA has no concurrent writer.
- **The rest is unchanged since pass 1.** The diff `7c2f7bb..6c9a8a9` touches only the validator, the model and
  tests. No dependencies changed.

### Scanners (CI, `security` workflow, run 47688798567 on `ad6307b`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146206311322 | pass |
| semgrep (`p/default`) | 146206311530 | pass |
| trivy | 146206311484 | pass |

The other checks of run 47688798681 also pass: lint, test, coverage, deny, architecture.

### Non-blocking, for A2 (FOGO-80)

- **N22:** rule 3 splits on `/` and `=` only. A value such as `--x=host:../y` passes. That is fine while no `fogon`
  option takes a `host:path` or comma-separated list of paths. When A2 or part B adds an option like that, extend
  the split.
- **N18 still applies.** Execution must take only a `ValidatedScenario`, and removing the `needs part A2` refusal
  must be the only change to the validation path.

## Pass 1: PR #52 at `4b986ed` (code at `8c51aab`): **rejected**

- Threat model: `.fogon/reviews/FOGO-75-design.md` (FOGO-74 threat model, a prompt-injected QA writes hostile
  scenarios).
- Result: **rejected**, 1 blocking finding, 3 non-blocking. Rejection 1 of 3 at this gate.

## Scanners (CI, `security` workflow, run 47687380946 on `4b986ed`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146201872287 | pass |
| semgrep (`p/default`) | 146201872552 | pass |
| trivy | 146201872591 | pass |

The other checks of run 47687380984 also pass: lint, test, coverage, deny, architecture. There are no new
third-party dependencies. The new crate `fogon-qa-runner` depends only on `fogon-core` and has `tempfile` as a
dev-dependency.

## What is right

- **Nothing can run.** `fogon qa run` exits 2 on every path. A valid request is refused with
  `needs part A2 of FOGO-74`, and part B keys with `needs part B of FOGO-74`.
- **The parser is strict.**
  - `deny_unknown_fields` is set on every struct.
  - Aliases are off (`max_aliases = 0`, no replay).
  - Merge keys, tags, duplicate keys and multiple documents are refused.
  - The read is bounded at 64 KiB + 1 and checked after opening (dev/ino compared, no symlink).
- **Errors name fields, never values.** Keys and names go through `quote` (control and format characters escaped,
  truncated).
- **The environment allowlist matches rule 4 exactly.**
- **Destinations and sources match rules 1 and 2.**
  - Destinations are relative, with no `..` segment and no leading `/` or `~`.
  - Each source component is checked not to be a symlink and must exist. The source is canonicalized inside every
    checkout, including `--base` (N14).
- **The checkouts match the spec.** They are canonicalized, inside the working directory, not equal to it, and not
  nested.
- **Design notes applied.**
  - N13: `file:` is refused; attached short options are checked for a leading `/` or `~`.
  - N17: one validator.
  - N18: `ValidatedScenario` can only be built by `validate`.

## Blocking findings

### F1: rule 3 misses a `..` segment right after `=` or after an attached short option

- **Where:** `crates/fogon-core/src/qa/domain/validate.rs:298-320` (`value_violation`). The `..` check runs only on
  the whole value, split on `/` (`segments_have_dotdot(value)`, line 316). The `=` and attached-option candidates
  are checked only for a leading `/`, `~` and `file:`.
- **Impact:** the first `..` after `--opt=` or `-o` is part of the segment `--opt=..`, so it is not seen. These
  pass the validator today:
  - `--config=../secret`
  - `--dir=..`
  - `-o../x`
  - an env value `X=../y`

  The step's `cwd` defaults to the scenario temp directory. That directory sits directly in the user's system temp
  directory. So once A2 runs steps, a hostile scenario can make a built `fogon` read or write one level above the
  scenario temp directory. Reads land in evidence that QA commits to a public repository. This is exactly what
  rule 3 ("paths reach a step only through `{tmp}` and `{home}`") and design finding F2(c) exist to stop. A1 is
  the confinement half, and N18 makes A2 rely on this validator unchanged. So the gap has to be closed here.
- **Fix:**
  - Apply the `..` segment check to every candidate: the whole value, the part after the first `=`, and the part
    after an attached short option. Or split on `=` as well as `/`.
  - Add test cases to `hostile_values_are_refused_everywhere_they_can_appear`: `--config=../x`, `--dir=..` and
    `-o../x`.

## Non-blocking findings

- **N19, `Input::Wait` accepts unknown keys.** `Input` is `#[serde(untagged)]` and its `Wait` variant has no
  `deny_unknown_fields`. So `{ line: y, foo: z }` parses, and `foo` is silently ignored. This is harmless now
  (`input` is a part B key and is refused), but make it strict before part B. A named struct with
  `deny_unknown_fields` inside the untagged enum is enough.
- **N20, short-option clusters.** An attached value is detected only right after the first letter. `-vo/abs`
  (flag `-v`, then `-o` with a value) would pass. No `fogon` binary has short options today, so this is not
  exploitable. When one adds a short option that takes a value, or as a simpler rule now, refuse a single-dash value
  that contains `/` or `~` anywhere.
- **N21, the scenario file read follows intermediate symlinks.** `read_scenario` opens the canonical path. A
  directory component swapped for a symlink between `canonicalize` and `open` would be followed, because only the
  last component is compared. Exploiting it needs a concurrent writer, which QA does not have. I accept it as
  residual risk; `openat` with `O_NOFOLLOW` per component would close it.

## Acceptance criteria check

AC 3 (A1 cases) and AC 24 are implemented and tested. AC 3's value case (`work/../../x`) passes. But the rule it
tests is incomplete (F1), so AC 3 is not met for values until F1 is fixed.
