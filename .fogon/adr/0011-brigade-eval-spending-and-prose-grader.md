# ADR 0011: Brigade evals — when real runs spend tokens, and who grades the prose

Status: accepted (2026-12-06, by Andrew, relayed by the human on FOGO-59). Decision 1: "Andrew decided decision 1
of ADR 0011: A ... cap 5M tokens per run". Decision 2: "Andrew decided decision 2 of ADR 0011: B (Sonnet 5.5 grades
prose, no tools, strict JSON output, only on records of real runs and only on demand)".
Date: 2026-12-06
Issue: FOGO-59 (spec: `.fogon/specs/FOGO-59.md`)
Deciders: the human (D39, and the FOGO-59 issue: real runs spend the human's subscription, so their trigger,
frequency and budget are the human's decision, not a default). The Architect recommends; the Chief of Staff presents
the options.

## Context

FOGO-59 adds brigade evals (D48): cases on a fixture repository graded by their effects, plus a versioned rubric for
prose. Most of it costs nothing: validating the suite, the grader's goldens on committed records, and a scripted
end-to-end replay against the emulators all run in `make check` on every PR (tiers T0–T2 of the spec). Only two
things spend tokens:

- **T3, real runs**: the real provider runs a role on a case. It is the only way to know whether a `ROLE.md` or
  workflow change makes the brigade better or worse.
- **T4, model-graded prose**: a model answers rubric questions a deterministic check cannot (is a message to the
  human clear for a non-technical reader, are a verdict's findings actionable).

No new production dependency, framework or service is involved: both use the provider CLI the brigade already uses
(Claude Code, with the subscription login of D32). Two decisions remain.

### Cost estimate (assumptions, to be replaced by the first measured run)

No eval has run yet, so these are estimates from the shape of a brigade turn on a tiny fixture: about 25–40 tool
calls, which is roughly 1.5M cache-read tokens, 150k cache-write, 30k uncached input and 25k output per role turn.
Prices are Fogón's default price table (`crates/fogon-core/src/metrics/domain/cost.rs`, API list prices read on
2026-12-06). With a subscription there is no bill: the same tokens use up the plan's usage limits instead.

| Unit | Opus 5.5 | Sonnet 5.5 | Wall time |
| --- | --- | --- | --- |
| One role turn (one case, one sample) | ~1.7M tokens, ~$1.70 | ~$0.85 | 10–20 min |
| Full suite v1 (6 cases, one sample) | ~10M tokens, ~$10 (range $5–25) | ~$5 | 1–2 h, one case at a time |
| Full suite, 3 samples per case | ~30M tokens, ~$30 | ~$15 | 3–6 h |
| Prose grading of one case's messages (T4) | ~$0.30 | ~$0.15 | < 1 min |

A typical change touches one role: its 1–2 cases, run on the baseline and on the candidate, is 2–4 turns, about
$3–7 at Opus prices, 30–60 minutes. Reusing a stored baseline record with the same inputs halves it.

## Decision 1: trigger, frequency and budget of real runs (T3)

### Option A (recommended): on demand, per change, with a per-run cap

The human (or their own assistant, D46) runs `fogon eval run` by hand before syncing a `ROLE.md` or workflow change:
only the cases of the changed roles, baseline and candidate, one sample each; three samples only for a case whose
result flipped. Every run shows the estimate and asks for confirmation on the terminal; a cap per invocation (default
**5M tokens**, about $8 at Opus prices) refuses bigger plans and stops a run that crosses it. Brigade agents can never
start one (no terminal).

- Pros: spends only when something changed and only on what changed (about $3–7 per change); no automation to build
  now; the human sees every spend before it happens.
- Cons: relies on discipline: a change synced without running the evals is not caught. Model or provider updates
  that change behavior without any `ROLE.md` change go unnoticed until the next eval.

### Option B: mandatory before applying a brigade change

Like A, but `fogon sync --apply` refuses to apply a changed `ROLE.md` or workflow unless there is a passing set of
candidate records whose inputs match the files being applied.

- Pros: cannot be forgotten; it makes D48's "before changing a `ROLE.md`" a gate instead of a habit.
- Cons: same token cost per change as A, but also for typo fixes (unless exempted, which reopens the hole); needs a
  change to `fogon sync` that is a follow-up issue (outside FOGO-59); more friction while the roles still change
  daily (D46: until the MVP, Andrew and his assistant change them).

### Option C: A, plus a scheduled full suite

A, plus the whole suite with three samples on a schedule (for example weekly, on the Mac mini as the agent user) to
detect drift from provider or model updates.

- Pros: catches regressions nobody caused on purpose (a new model, a new Claude Code version); builds a history for
  Phase 3's measurements.
- Cons: about $30 per week at Opus prices (~$120 a month), or 3–6 hours of subscription limits per week, spent even
  when nothing changed; needs a non-interactive way to confirm spending and a scheduler: a follow-up issue.

### Recommendation

**A, with a 5M-token cap per invocation.** It answers the question D48 asks (is this change better or worse) at the
lowest cost and with nothing to automate yet. Revisit B when the roles stabilize after the MVP (D46) and C when Phase 3
needs a baseline over time; both build on A without rework.

## Decision 2: does a model grade the prose, and which one (T4)

The deterministic rubric checks (header shape, transition matches the real status change, artifacts exist, language
of messages to the human, no local paths, length, one final comment) run on every record at no cost in all options.

### Option A: no model, deterministic checks only

- Pros: free, fully reproducible, nothing new to trust.
- Cons: the qualities that matter most for D45 (plain words, options with consequences, a recommendation with its
  reason) and for verdicts (each finding actionable) are only judged by the human reading the records.

### Option B (recommended): Sonnet 5.5 (`claude-sonnet-5-5`) grades the `judge` criteria

Run through the same provider CLI and login, with every tool disabled, the message passed as quoted data, a strict
JSON answer (anything else is "ungraded", never "pass"), and the grader model and rubric version stored with each
judgment so results from different graders are never compared. Only on records of real runs, only when asked
(`fogon eval grade --judge`).

- Pros: about $0.15 per case, negligible next to the run itself; strong enough to judge clarity and structure
  against explicit pass/fail anchors; a different model from the brigade's default (Opus) reduces a model grading its
  own writing.
- Cons: not reproducible to the letter (a judgment can change between samples); a model's judgment is a signal, not
  proof; one more thing to keep pinned when models change.

### Option C: Opus 5.5 (`claude-opus-5-5`) grades

- Pros: the strongest judge available on the subscription.
- Cons: about twice the cost of B (~$0.30 per case, still small); the same model as the brigade grades its own prose.

### Recommendation

**B, Sonnet 5.5**, pinned by model id in `evals/rubric.yaml`; changing the grader model bumps the rubric version.

## Decision

### Decision 1: accepted, option A (2026-12-06)

Real provider runs (T3) happen only on demand, per change: `fogon eval run` runs only the cases of the changed roles
(or of the changed workflow steps), on the baseline and on the candidate, after a confirmation typed on an
interactive terminal, with a hard cap of **5,000,000 tokens per invocation** (all four token kinds, as `fogon stats`
counts them). No brigade agent can start one. No scheduled run and no `fogon sync` gate. The spec's Part E
implements it (decisions E1–E9); the cap is a constant in the code, and changing it is a new decision of the human.

**Amended by D86 (2026-12-09):** the cap is **50,000,000 tokens per invocation**, and a case without `budget.tokens` is
planned at 400,000 tokens. The first real run spent about 195,000 tokens per run (mostly cache reads), so 5,000,000
held two runs: one case, one repeat, while measuring one experiment needs every case on both sides three times.

### Decision 2: accepted, option B (2026-12-06)

Sonnet 5.5 (`claude-sonnet-5-5`) grades the rubric's `judge` criteria, through the same provider CLI and login, with
every tool disabled, the message passed as quoted data and a strict JSON answer (anything else is `ungraded`, never
`pass`). It runs only on records of real runs and only on demand (`fogon eval grade --judge`, confirmed on a
terminal). The grader model is pinned in `evals/rubric.yaml` and checked against a constant of approved grader models
in the code; using another model is a new decision of the human. Each judgment stores the grader model, rubric version
and grader prompt version, and judgments are only compared when all three match. The spec's Part F implements it
(decisions F1–F7).

## Consequences

- Parts A–D of the spec (tiers T0–T2) do not depend on this ADR. Part E implements decision 1 and Part F decision 2;
  both proceed after their design review.
- Decision 1 (A): `fogon eval run` ships with confirmation and the cap; no `fogon sync` change and no scheduler. Drift
  from model updates is caught only when someone runs the evals. Options B and C stay available as follow-ups.
- Decision 2 (B): Part F is built; judgments are stored in records and compared only between the same grader model,
  rubric version and grader prompt version. A judgment is a signal, not proof: it never turns a failed case into a
  pass, and an `ungraded` answer is reported, not counted as a pass.
- The estimates above are replaced by the first measured run's numbers in the PR of Part E.
