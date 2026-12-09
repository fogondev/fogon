# E-NNN: <short name>

- **Status:** proposed | measuring | kept | dropped
- **Kind:** behavior (evals) | permission (guard lists)
- **Toggle:** `<where it is switched on, off by default>`
- **Decision:** `D<N>` when it is kept, or the reason it was dropped

## Change

One line: what changes for the brigade.

## Hypothesis

"With this change, <metric> goes <down/up> because <reason>."

## Main metric

The one number that must improve, and where it comes from (`fogon eval run`, the guard lists, `fogon stats`).

## Guards

The numbers that must not get worse. For a behavior change, always: the eval pass rate per case.

## Decision rule

Written before measuring, with numbers. Example: "Kept when the aggregate pass rate verdict is not `worse` and the
95% interval of the change in median tokens is entirely below 0 and its upper end is -10% or lower. A tie keeps the
baseline."

## How it is measured

The exact command, the cases and the number of repeats. Example:

```sh
make experiment E=E-NNN   # builds the candidate pack from docs/experiments/E-NNN/roles and runs the eval
```

## Result

Filled after measuring: the numbers of both sides, the command's report path, the decision and the date.

## Real use

After it is switched on: the per-event rates watched, for how long, and what was seen.
