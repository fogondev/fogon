# E-001: `fogon handoff` writes the handoff header

- **Status:** accepted for five roles (D87); not for QA
- **Kind:** behavior (evals)
- **Toggle:** `handoff_tool`, per role (`fogon handoff` in the role's `permissions.commands`); on for architect,
  chief-of-staff, ciso, developer and devops, off for qa; recorded in each run's recipe (`toggles`)
- **Decision:** kept for five roles, 2026-12-09 (D87); QA stays on the hand-written header and goes to E-005

## Change

Agents post a handoff or verdict with a `fogon handoff` command (or MCP tool) that writes the fenced ```yaml header
from typed fields, instead of writing the header by hand from the `ROLE.md` prose. With the toggle on, the `ROLE.md`
paragraphs that teach the header format are replaced by one line pointing to the command.

## Hypothesis

"With this change, malformed headers go down because the format is enforced by code instead of remembered from prose
(FOGO-190: the Chief of Staff dropped the ```yaml fence and the guard refused the transition)."

## Main metric

Runs whose message fails the rubric's `header_valid` check, over all runs of the cases that post a header
(`fogon eval run`, per side).

## Guards

- The eval pass rate per case: no case passes fewer runs than the baseline.
- Median tokens per case: may not rise more than 10%.

## Decision rule

Kept when the candidate has fewer `header_valid` failures than the baseline, or both have none and the candidate's
`ROLE.md` files are shorter; and both guards hold. Anything else keeps the baseline (a tie keeps the simpler option).

The program reads this block (`fogon eval compare --card`) and prints the verdict of the rule above, check by check:

```yaml
fogon: experiment-rule
main: {metric: failures, criterion: header-valid, fewer: true, label: invalid headers}
guards:
  - {metric: passes, not: lower, scope: each_case}
  - {metric: tokens, at_most: 10, scope: each_case}
```

## How it is measured

```sh
make experiment E=E-001
```

Every case whose inputs differ (all roles that post headers). If the plan exceeds the 50,000,000 token cap, run it in
two invocations with `--case` and keep both report paths.

## Result

`make experiment E=E-001`, 2026-12-09: 18 cases, 3 runs per side, 108 runs, 32,895,345 tokens. Records and the
comparison in [`E-001/runs/95d242a893fcfc67`](E-001/runs/95d242a893fcfc67/report.txt).

- Main metric: runs with a `header_valid` failure, 21 (baseline) -> 0 (candidate), over the 11 cases where the
  baseline had any (architect 3, ciso 3, developer 2, devops 2, qa 1 case).
- Pass rate: 20/54 = 37.0% [25.4%, 50.4%] -> 24/54 = 44.4% [32.0%, 57.6%]; paired difference [-1.9, +18.5] points,
  tie (within noise). No case passes fewer runs.
- Median tokens, all runs: 294,283 -> 227,051, change [-35.2%, +3.4%] (tie); cost [-34.2%, -1.3%] and time
  [-32.3%, -1.0%] lower.
- Token guard per case (at most +10%): holds in 17 cases and breaks in one, `qa-writes-tests-only`,
  215,014 -> 430,299 (+100%; baseline runs 213k / 215k / 460k, candidate 416k / 564k / 430k). QA has to write its
  `criteria:` list to a separate fields file, which costs turns.

Decision by the rule: kept for the five roles whose cases hold both guards; not for QA, whose case breaks the token
guard (2026-12-09, Andrew). E-005 will measure a QA handoff that does not cost more.

The cases fail for reasons the change does not touch (both sides): `unsupported_calls` (the emulator lacks
`multica issue pull-requests`, `gh pr list --state all`, `gh pr checks`, `multica issue runs`, `--full`), and some
expectations (`verdict: rejected` where `approved` is expected, status and recipients). Those are the next fixes to the
eval, not to this change.

## Real use

From 2026-12-09, for two weeks of brigade work, `fogon stats --rates` grouped by recipe:
`malformed_headers_per_100_agent_messages` and `guard_refusals_per_100_runs_by_rule` for the handoff rules, against the
recipe before the switch.
