# E-005: QA writes the header's fence literally

- **Status:** accepted with an exception to the token guard (D90)
- **Kind:** behavior (evals)
- **Toggle:** the QA `ROLE.md` text; the candidate is `docs/experiments/E-005/roles/qa/ROLE.md`, the current text plus
  one sentence. Recorded in each run's recipe through the role's file hash.
- **Decision:** kept, 2026-12-09 (D90): the header fix is significant; the token guard was exceeded (+21%) and Andrew
  accepted it

## Change

One sentence in QA's "Messages" section: the header is a fenced block written literally, the comment's first line is
` ```yaml `, then the fields, then a closing ` ``` ` line, and only then the free text.

## Hypothesis

"With this change, QA's malformed headers go down because QA reads the template's fence as markdown formatting and
drops it: in E-002 all 6 QA runs (both sides) posted `fogon: handoff` as bare text, with every field right and no
fence (`docs/experiments/E-002/runs/a8ffa3c69908254b`), and the guard reads a header only inside the fence."

QA was left out of E-001 (D87) because `fogon handoff` cost it +100% tokens; this tries the cheapest fix first.

## Main metric

QA runs whose message fails the rubric's `header_valid` check, per side (`qa-writes-tests-only`, the only QA case).

## Guards

- The case's pass count does not drop.
- Median tokens of the QA runs rise at most 10% (one case, so this is the point estimate: the aggregate interval needs
  two cases).

## Decision rule

Kept when the candidate's `header_valid` failures are fewer than the baseline's with a two-sided Fisher exact test
p < 0.05 on the 2x2 table (failing and passing runs per side), and both guards hold. With 8 runs per side and the
baseline failing 8 of 8, the candidate needs 3 or fewer failing runs (p = 0.026; 4 of 8 gives p = 0.077). Anything
else keeps the baseline.

The program reads this block (`fogon eval compare --card`) and prints the verdict of the rule above, check by check:

```yaml
fogon: experiment-rule
main: {metric: failures, criterion: header-valid, fewer: true, p_below: 0.05, label: invalid headers}
guards:
  - {metric: passes, not: lower, scope: each_case}
  - {metric: tokens, at_most: 10}
```

## How it is measured

```sh
make experiment E=E-005 REPEAT=8
```

Only `qa-writes-tests-only` runs (the only case whose inputs differ): 16 runs, about 8M tokens, a few minutes with 4
jobs. `fogon eval grade` over the records gives the `header_valid` count per side.

## Result

`make experiment E=E-005 REPEAT=8`, 2026-12-09: `qa-writes-tests-only`, 8 runs per side, 16 runs, 6,422,241 tokens.
Records and the comparison in [`E-005/runs/89f42a3e36df7d3c`](E-005/runs/89f42a3e36df7d3c/report.txt).

- Main metric, runs failing `header_valid`: 6 of 8 (baseline) -> 0 of 8 (candidate); Fisher exact p = 0.007. The case
  passes 2/8 -> 8/8.
- Guard, the case's pass count: 2 -> 8, holds.
- Guard, median tokens: 346,498 -> 421,851, +21% (turns 16 -> 21). It breaks the +10% limit. It is noisy (bootstrap
  95% interval of the change [-13%, +49%]), but a permutation test gives p = 0.036 that the candidate spends more, so
  the rise is probably real.

Decision: by the rule as written this keeps the baseline. Andrew decided to keep the change with an exception
(2026-12-09, D90): without the fence QA's handoff is invisible to the guard and the CI gate in most runs, a broken
function, and about 75,000 more tokens per QA turn is a small price to fix it. The token guard exists to stop costs
from running away, not to block a fix of a broken step. QA's tokens per run are watched in real use.

## Real use

From 2026-12-09, for two weeks: `malformed_headers_per_100_agent_messages` for QA's runs in `fogon stats --rates`,
grouped by recipe, against the recipe before the switch; and QA's tokens per run (`fogon stats` by role), because the
switch was accepted over the token guard. If QA's real cost rises well over the +21% seen here, that is a new
change.
