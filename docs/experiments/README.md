# Experiments: how a brigade change is kept or dropped

Every change to how the brigade works is an experiment (D85): it is measured against what we have, and a number
written down before measuring decides whether it stays. Nobody, human or agent, says "this is better" without that
number.

A change to how the brigade works is a change to one of its inputs, listed in
[`brigade-inputs.txt`](brigade-inputs.txt): what each role is told and allowed (`roles/`, the workflow), the guard
and its transition rule, the CI gate, the runtime a turn runs in, and the memory. A pull request that touches one of
them names its card, or states that it is a fix, in one line of its body:

```text
Experiment: E-001
Experiment: fix: the guard dropped verdicts with a flow map
```

The `experiments` workflow (`scripts/check_experiment.py`) checks that line and that the card exists. It runs again
when the body is edited.

## The flow

**1. Classify the change.**

| Kind | What changes | Proven with |
| --- | --- | --- |
| Behavior | how the agents act, what they cost, the quality of what they deliver (including the model of a role: `defaults.model` in its `ROLE.md`) | evals: the same cases on both sides |
| Permission | what the guard allows or refuses | the guard lists: dangerous actions 100% refused, legitimate commands 0 refused |
| Fix | a bug or a security hole | tests, as any pull request; there is no better or worse to measure |

A fix ends here.

**2. Write the card before implementing.** Copy [`TEMPLATE.md`](TEMPLATE.md) to `E-NNN-<name>.md` (the next free
number) and fill in the change, the hypothesis, the main metric, the guards and the decision rule with numbers.
Andrew approves the card, above all its decision rule. The rule is written first so the result cannot be explained
away afterwards.

**3. Implement it switched off.** Behind a toggle, with its tests, merged off. Nothing that runs today changes.

**4. Measure.**

- Behavior: `make experiment E=E-NNN [JOBS=4]` (it builds the candidate pack and runs `fogon eval run --baseline roles --candidate <pack> --repeat 3 --jobs 4`; `JOBS` is how many runs go at once, 1 to 8, the same tokens in less time). It spends tokens of Andrew's
  subscription, shows the most it may spend and asks first, and refuses to run inside an agent: Andrew runs it.
- Permission: the guard lists. They spend no tokens; an agent or CI runs them.

The report goes into the card's "Result", and the evidence goes into git (D88): `make experiment` copies the run's
records to `docs/experiments/E-NNN/runs/<run id>/baseline/` and `candidate/` with `report.txt`, the output of
`fogon eval compare` over them. Commit that directory in the pull request that fills the result. Anyone can recompute
the decision later, with no tokens: `fogon eval compare docs/experiments/E-NNN/runs/<run id>/baseline
docs/experiments/E-NNN/runs/<run id>/candidate`. The records hold the fixtures' synthetic issues, the effects and the
token counts, redacted like every record (`evals/README.md`); nothing from real projects.

**5. Decide by the card's rule.** Use the aggregate verdicts of `fogon eval run` / `fogon eval compare` (pass rate
with its 95% interval and the paired difference, then tokens, cost and time; see "Reading a comparison" in
`evals/README.md`), never a single case: with 3 runs per case a case's difference is always within noise.

- Better: the aggregate interval is entirely on the good side. Switch it on and record a decision `D<N>` in
  `docs/DESIGN.md` with the number that justifies it.
- Worse: the interval is entirely on the bad side. It stays off, and the card says why, so nobody tries it again blind.
- Tie (within noise): the simpler side wins. A change that adds complexity and improves nothing does not go in.

**6. Watch real use** for one or two weeks: the per-event rates by recipe (guard refusals per 100 runs, malformed
handoffs per 100 handoffs, human interventions per issue). They come from `fogon stats --rates`, grouped by brigade
recipe (the commit and the toggles the runs were made with; see `docs/usage/stats-sheet-and-rates.md`), so a change's
rates are read next to the previous recipe's. When one gets worse, that is a new change, back to step 1. At the end
of the period, `fogon stats --rates --since <the switch date> --json > docs/experiments/E-NNN/rates-<date>.json` and
a short reading in the card's "Real use" close the experiment in git; the rates live in the local state
(`~/.fogon/state.db`) until then.

## Why the same cases on both sides

Two different issues differ more than two versions of the brigade do: if the second batch of features is cheaper,
it may just have been easier. Quality and cost are therefore judged only with the eval cases, which run the same
task on both sides, several times, because a model does not answer the same way twice. Real use gives rates per
event, which do not depend on the feature (a malformed handoff is wrong in any feature), and never a comparison of
quality or cost between different features.

## Who does what

| Step | Claude or the brigade | Andrew |
| --- | --- | --- |
| 1-3 Classify, card, implement | does or proposes it | approves the card |
| 4 Measure | guard lists and tests | `fogon eval run` |
| 5 Decide | applies the rule and shows the number | confirms; decides when a `D<N>` is involved |
| 6 Watch | the weekly report | reads it |
