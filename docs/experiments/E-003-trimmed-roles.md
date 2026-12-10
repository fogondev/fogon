# E-003: the same rules in shorter role texts

- **Status:** proposed
- **Kind:** behavior (evals)
- **Toggle:** the `ROLE.md` bodies; the candidate is `docs/experiments/E-003/roles/<role>/ROLE.md` for the six roles
  that run a model (ci-gate is mechanical). Front matter is identical; only the instructions are shorter. Recorded in
  each run's recipe through the roles' file hashes.
- **Decision:** pending

## Change

Each role's instructions say the same rules in fewer words: repetitions, explanations and narrative removed, every
rule, command, path, template and decision reference kept. The bodies shrink by 4% to 12% (9,738 -> 9,011 words,
-7.5%); the target was 40%, but the texts are almost all rules and every deeper cut lost one.

| Role | Body words | Change |
| --- | --- | --- |
| chief-of-staff | 3,252 -> 3,049 | -6% |
| architect | 1,482 -> 1,354 | -9% |
| ciso | 1,259 -> 1,113 | -12% |
| developer | 1,200 -> 1,098 | -9% |
| devops | 1,381 -> 1,277 | -8% |
| qa | 1,164 -> 1,120 | -4% (D90's fence sentence untouched) |

## Hypothesis

"With shorter role texts the brigade spends fewer tokens, because the role text is read on every turn and the agent
has less to reconcile, without passing fewer cases, because no rule was removed."

Expected size of the effect, estimated before measuring from E-002's baseline records: a run has a median of 19
model turns, each re-reading about 22,000 tokens of context (96% of a run's tokens are cache reads). About 130 fewer
tokens per turn is about 2,500 per run, roughly 0.6% of the median 415,000, far inside the noise of the last runs (a
95% interval about 30 points wide). The likely result is a tie. Andrew decided to measure it anyway (2026-12-10).

The rule-by-rule review for each role is in `docs/experiments/E-003/inventory/<role>.md`: every rule of the current
text, where it is in the shorter one, and whether it was kept, merged or dropped as a repetition. Andrew approves the
texts before measuring.

## Main metric

Median tokens over all runs, `fogon eval run` (the 18 cases).

## Guards

- The aggregate pass rate is not `worse`.
- The median time is not `higher`.

## Decision rule

Kept when the whole 95% interval of the change in median tokens lies below 0% (a reduction the data can show), and
both guards hold. Anything else keeps the baseline, because a shorter text that saves nothing measurable is not worth
the risk of a rule read differently.

```yaml
fogon: experiment-rule
main: {metric: tokens, interval_below: 0}
guards:
  - {metric: pass_rate, not: worse}
  - {metric: time, not: higher}
```

## How it is measured

```sh
make experiment E=E-003
```

Every case runs, because every role that runs a model changes: 18 cases, 3 runs per side, 108 runs, about 40M tokens
with the production models, about 30 minutes with 4 jobs.

## Result

Filled after measuring.

## Real use

After it is switched on, for two weeks: tokens per run by role (`fogon stats`) and
`malformed_headers_per_100_agent_messages` and refusals per 100 runs in `fogon stats --rates`, grouped by recipe,
against the recipe before the switch.
