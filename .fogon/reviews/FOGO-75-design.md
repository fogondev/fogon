# FOGO-75 design review (CISO)

- Scope: part A1 of FOGO-74 (scenario schema, parsing and input confinement for `fogon qa run`).
- Design: `.fogon/specs/FOGO-74.md` on `fogon/FOGO-74` at `f919326` ("Size and split"), ADR 0013 (decision 3 C).
  The threat model is the FOGO-74 one (`.fogon/reviews/FOGO-74-design.md` on `fogon/FOGO-74`, pass 2 approved). It
  still applies unchanged.
- Result: **approved**, 0 blocking findings, 6 non-blocking.

## What changed and why it is safe

Only the "Size and split" section changed. Part A (about 1,500 lines estimated) became:

- A1 (this issue): validation only.
- A2 (FOGO-80): execution.

The rules, the threat model and the acceptance criteria are the ones approved in FOGO-74 pass 2.

The split helps security:

- **The confinement is reviewed alone.** All four "Paths and values" rules (env allowlist, destinations, sources,
  values) and the checkout location preconditions are in one pull request. The main threat is a prompt-injected QA
  writing a hostile scenario. These rules are the whole defense against it.
- **A1 cannot execute.** A scenario that passes every check is refused with exit 2 and `needs part A2 of FOGO-74`. So
  an A1-only build cannot build, create files, start processes, or report a passing run. A part B key is refused
  with `needs part B of FOGO-74`.
- **The deferred checks need the build or run time.** These move to A2: `run[0]` and the `path_links` target (both
  need the build output), the per-component and `create_new` destination checks (AC 3a), the git and `--out`
  preconditions, and the build environment. Nothing in A1 depends on them, because A1 acts on nothing.

## Non-blocking findings

For the A1 Developer (N13–N17) and for A2 (N18). The A2 notes are repeated here so they are not lost between the two
pull requests.

- **N13 (A1): the pass 2 value notes are not in the spec.** N10 (attached short options: refuse `-o/abs`, `-C~/x`)
  and N12 (refuse the `file:` scheme in values) of `FOGO-74-design.md` were addressed to part A. Rule 3 and AC 3 do
  not carry them. They belong to rule 3 and so to A1. Implement both, with one test case each. I will check for them
  at `security_review`.
- **N14 (A1): sources must be validated against the checkout being run.** Rule 2 says "relative to the checkout being
  run", but this issue says "canonicalized inside `--repo`". When `--base` is given, A1 should also validate every
  source against `--base`. Otherwise a base-run source is never checked. This is cheap, and the code is the same.
- **N15 (A1): read the scenario file without a race.** Open it with `O_NOFOLLOW` (or check the canonical path and
  `symlink_metadata` on the opened file). Read through a bound (`take(64 KiB + 1)`), not read-then-check. Make sure
  YAML anchors and aliases cannot amplify the document: either refuse aliases or rely on a parser limit, with a test.
- **N16 (A1): sanitize error messages.** The messages name the scenario and the field, and keys and values come from
  attacker-written YAML. Do not echo raw values. Escape control characters in any echoed key or name, so a scenario
  cannot inject terminal escapes into QA's output or its report.
- **N17 (A1): one validator.** Put the validation in one place in `qa/domain`, as a pure function returning every
  refusal reason, and test it directly. The CLI only calls it, and the `qa/scenarios/` test (AC 24) calls the same
  function.
- **N18 (A2, FOGO-80): run only validated scenarios.** The execution entry point should accept only a type that A1's
  validator alone can construct (for example `ValidatedScenario`). That way no code path builds or runs an
  unvalidated scenario. Keep every A1 check before the build, as the spec's precondition order says. Removing the
  `needs part A2` refusal must be the only change to the validation path.

## Acceptance criteria check

A1 carries:

- AC 3, every case except the `run[0]` and `path_links` target cases. This covers the env allowlist with the named
  refused and accepted keys, destinations, sources (including symlinks), values, and checkouts.
- AC 24.

A2 carries AC 1, 2, the two build cases of AC 3, AC 3a–3c, 4, 5, 8, 9 and 11. No security-relevant criterion falls
between the two parts.
