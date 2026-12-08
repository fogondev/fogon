# FOGO-144 QA report (round 2)

- Head: e447af23c0e2d9432ac90d6a4dd56af4c89fcc94 (pull request #109; code identical to 2bc8c3b, the head only adds the integration report) · Base: develop 5776c55dfa97ea6ea8e9173c6090c0a9118b8a6f
- Environment: macOS (Darwin 25.2.0), agents' user, runner `fogon qa run` (its `--version` is refused by the QA guard)
- Budget: 0 exploratory scenarios

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| AC1-AC10, AC12-AC17, AC14b, AC14c, AC21, AC22 (domain, application, adapter tests) | PASS (CI) | `ci` workflow run 47998668012 on 2bc8c3b: success (`test`, `coverage`, `lint`, `deny`, `architecture`). The run on e447af2 (47999223298) was still running when I decided |
| AC18-AC20 (hook as a binary, emulators) | PASS (CI) | `crates/fogon-cli/tests/gate.rs` runs in `test`, run 47998668012. Through the runner the Multica emulator did not start (`pass-1-gate`), so the green/red/conflict paths are NOT RUN here |
| AC19 (invalid options or unreadable run access: block decision, exit 0) | PASS | runner scenario `gate-noemu`: `pass-4-gate.evidence.md`, head steps 1 and 2 PASS; the stdin stall of round 1 (F2) is gone |
| Required check `gitleaks` | NOT RUN (red, external) | run 47998667926 fails; per the human's note it is FOGO-96's fixture, fails every open PR until PR #110 merges (still open). I did not read the log (sandbox). Needs a rebase on `develop` after #110 before the merge; for the human at The Pass |

## Before and after
`fogon gate` does not exist on the base (`pass-4-gate`: base steps fail with "unrecognized subcommand"). The spec asks for it.

## Reproduced bugs
Round 1 F2 (hook stalls on open stdin): base has no gate command; head round 1 TIMED OUT (`pass-2-gate`), head now PASS (`pass-4-gate`).

## Exploratory
Not tried: Ctrl-C at the hook, second run with the lock held, read-only `~/.fogon/run`, unset variables.

## Repository hygiene
No generated or binary artifacts added. The pull request changes nothing under `qa/scenarios/**` or `qa/seeds/**`.

## Findings
None blocking. Round 1 F1 (`coverage` red) is fixed: `coverage` is green on 2bc8c3b (run 47998668012). Open note: `gitleaks` red until PR #110 merges.
