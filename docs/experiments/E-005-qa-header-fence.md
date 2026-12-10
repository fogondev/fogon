# E-005: QA writes the header's fence literally

- **Status:** proposed
- **Kind:** behavior (evals)
- **Toggle:** the QA `ROLE.md` text; the candidate is `docs/experiments/E-005/roles/qa/ROLE.md`, the current text plus
  one sentence. Recorded in each run's recipe through the role's file hash.
- **Decision:** pending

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

## How it is measured

```sh
make experiment E=E-005 REPEAT=8
```

Only `qa-writes-tests-only` runs (the only case whose inputs differ): 16 runs, about 8M tokens, a few minutes with 4
jobs. `fogon eval grade` over the records gives the `header_valid` count per side.

## Result

Filled after measuring.

## Real use

After it is switched on, for two weeks: `malformed_headers_per_100_agent_messages` for QA's runs in `fogon stats
--rates`, grouped by recipe, against the recipe before the switch.
