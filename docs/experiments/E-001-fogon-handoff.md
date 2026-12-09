# E-001: `fogon handoff` writes the handoff header

- **Status:** proposed
- **Kind:** behavior (evals)
- **Toggle:** `handoff_tool`, off by default; recorded in each run's recipe (`toggles`)
- **Decision:** pending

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

## How it is measured

```sh
scripts/experiment_pack.sh E-001 <out> && fogon eval run --baseline roles --candidate <out> --repeat 3
```

Every case whose inputs differ (all roles that post headers). If the plan exceeds the 5,000,000 token cap, run it in
two invocations with `--case` and keep both report paths.

## Result

Filled after measuring.

## Real use

After it is switched on, for two weeks of brigade work, `fogon stats --rates` grouped by recipe:
`malformed_headers_per_100_agent_messages` and `guard_refusals_per_100_runs_by_rule` for the handoff rules, against the
recipe before the switch.
