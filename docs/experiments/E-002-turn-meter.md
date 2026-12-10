# E-002: a meter at the end of each turn

- **Status:** dropped
- **Kind:** behavior (evals)
- **Toggle:** `turn_meter`, off by default (`toggles: {turn_meter: true}` in the `ROLE.md` front matter; see
  `docs/usage/turn-meter.md`); recorded in each run's recipe (`toggles`)
- **Decision:** dropped, 2026-12-09: the token change is a tie within noise, not the -10% the rule asks for

## Change

A hook adds one line of context after each tool call: the turn number, the tokens used so far in the run and the time
since it started. Today an agent does not know how much it has spent or how long it has worked.

## Hypothesis

"With this change, tokens per case go down because an agent that sees its own spending stops exploring sooner, without
doing worse work."

## Main metric

Median tokens over all runs of each side, with the 95% interval of its change (`fogon eval run` / `fogon eval
compare`, "Reading a comparison" in `evals/README.md`).

## Guards

- The aggregate pass rate: its verdict is not `worse`.
- The median time over all runs: its verdict is not `higher`.

## Decision rule

Kept when the 95% interval of the change in median tokens lies entirely below -10%, and both guards hold. Anything
else keeps the baseline: the hook is one more piece to maintain, so a tie keeps the simpler option.

Rewritten before measuring (2026-12-09, Andrew): the first version judged each case on its own ("tokens drop 10% per
case", "no case passes fewer runs"), which with 3 runs per case is noise; E-001 showed it. The aggregate verdicts
exist since #180/#181.

The program reads this block (`fogon eval compare --card`) and prints the verdict of the rule above, check by check:

```yaml
fogon: experiment-rule
main: {metric: tokens, interval_below: -10}
guards:
  - {metric: pass_rate, not: worse}
  - {metric: time, not: higher}
```

## How it is measured

```sh
make experiment E=E-002
```

Every case. The candidate pack must carry the toggle, so that the eval renders the hook only for that side.

## Result

`make experiment E=E-002`, 2026-12-09, 4 jobs: 18 cases, 3 runs per side, 108 runs, 41,579,935 tokens, roles on their
production models (D89). Records and the comparison in
[`E-002/runs/a8ffa3c69908254b`](E-002/runs/a8ffa3c69908254b/report.txt).

- Main metric, median tokens over all runs: 415,355 -> 376,834, change [-19.8%, +10.7%]: tie (within noise). The rule
  asks for the whole interval below -10%.
- Pass rate: 24/54 = 44.4% [32.0%, 57.6%] -> 25/54 = 46.3% [33.7%, 59.4%], paired difference [-7.4, +11.1] points:
  tie. Not `worse`, so this guard holds.
- Median time: 68,967 -> 64,767 ms, change [-15.8%, +9.4%]: tie. Not `higher`, so this guard holds.
- By role the meter pulls both ways: fewer tokens and turns for the CISO and some Architect cases, more for DevOps
  (`devops-infra-task` +58%, `devops-integration-pass` +46%) and the Chief of Staff's question case (+21%).

Decision by the rule: dropped. The hook stays in the code switched off (no role sets `turn_meter`); production does
not change.

What the run showed beyond E-002, for the next experiments:
- QA's handoff header is invalid in every run on both sides (`header-valid` 0/3): QA still writes it by hand (D87
  left QA out). E-005 addresses it.
- Nine cases fail every run on both sides, so they cannot tell two packs apart: the Architect leaves
  `.fogon/specs/EVAL-N.md` where the case expects none, or asks the Chief of Staff instead of handing to the CISO; the
  CISO rejects the designs two cases expect approved; DevOps asks instead of handing off, or rejects an integration
  the case expects approved; the Developer names files differently from the case or opens a draft PR the case does
  not expect. Each is either a brigade weakness or a case that no longer matches the roles; they need a review case by
  case.
- Unsupported calls fell from about 100 (E-001) to 10, after #184: `gh run list`, `--json` on `gh pr list/view` and
  on `multica issue get` and `comment list`, `gh pr list --search`.

## Real use

After it is switched on, for two weeks of brigade work, `fogon stats --rates` grouped by recipe:
`failed_runs_per_100_runs` and `guard_refusals_per_100_runs`, against the recipe before the switch. `--rates` has no
tokens per run yet: implementing this card adds median tokens and cost per run to each recipe group.
