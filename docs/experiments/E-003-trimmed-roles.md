# E-003: the same rules in shorter role texts

- **Status:** dropped
- **Kind:** behavior (evals)
- **Toggle:** the `ROLE.md` bodies; the candidate is `docs/experiments/E-003/roles/<role>/ROLE.md` for the six roles
  that run a model (ci-gate is mechanical). Front matter is identical; only the instructions are shorter. Recorded in
  each run's recipe through the roles' file hashes.
- **Decision:** dropped, 2026-12-10: the token change is a tie within noise, not the proven reduction the rule asks for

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

`make experiment E=E-003`, 2026-12-10, 4 jobs: 18 cases, 3 runs per side, 108 runs, 41,809,334 tokens, roles on
their production models. Records and the comparison in
[`E-003/runs/a0922d3732b46eb8`](E-003/runs/a0922d3732b46eb8/report.txt). The run's own report failed (the installed
`fogon` predated `--card`); `report.txt` was produced right after with the same records and cases.

- Main metric, median tokens over all runs: 384,791 -> 369,956, change [-17.5%, +10.9%]: tie (within noise). The
  rule asks for the whole interval below 0%. This is the outcome estimated before measuring (about -0.6%).
- Pass rate: 39/54 = 72.2% -> 42/54 = 77.8%, paired difference [-5.6, +18.5] points: tie. Not `worse`, so this guard
  holds.
- Median time: 61,384 -> 56,341 ms, change [-19.6%, +8.0%]: tie. Not `higher`, so this guard holds.
- Single cases move both ways by 20-36% (Chief of Staff's hand-off -36%, QA +33%), the usual spread of 3 runs.

Decision by the rule: dropped. `roles/` does not change. The trimmed texts and inventories stay here as a reference.

What the run showed beyond E-003:
- The baseline passes 72% of runs, against 44% in E-002: the case repairs of #193/#194 work, and 15 of the 18 cases
  now pass on at least one side. Three still fail every run on both sides: `ciso-approves-safe-design`,
  `ciso-approves-security-review-with-head` and `devops-integration-pass`. They need another look.
- In `qa-writes-tests-only` the baseline (with D90's sentence) failed `header-valid` in 2 of 3 runs, but the fence
  was there: QA could not read the spec issue EVAL-15 (`issue not found`), invented acceptance-criteria ids, and the
  header was refused for them. The rubric's message ("the header is not a fenced ```yaml block") hides the real
  reason. Both are eval defects, not a QA regression.

## Real use

After it is switched on, for two weeks: tokens per run by role (`fogon stats`) and
`malformed_headers_per_100_agent_messages` and refusals per 100 runs in `fogon stats --rates`, grouped by recipe,
against the recipe before the switch.
