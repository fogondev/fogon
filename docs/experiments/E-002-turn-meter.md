# E-002: a meter at the end of each turn

- **Status:** proposed
- **Kind:** behavior (evals)
- **Toggle:** `turn_meter`, off by default (`toggles: {turn_meter: true}` in the `ROLE.md` front matter; see
  `docs/usage/turn-meter.md`); recorded in each run's recipe (`toggles`)
- **Decision:** pending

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

## How it is measured

```sh
make experiment E=E-002
```

Every case. The candidate pack must carry the toggle, so that the eval renders the hook only for that side.

## Result

Filled after measuring.

## Real use

After it is switched on, for two weeks of brigade work, `fogon stats --rates` grouped by recipe:
`failed_runs_per_100_runs` and `guard_refusals_per_100_runs`, against the recipe before the switch. `--rates` has no
tokens per run yet: implementing this card adds median tokens and cost per run to each recipe group.
