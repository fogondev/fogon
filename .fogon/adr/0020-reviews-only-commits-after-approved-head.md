# ADR 0020: A later head is accepted when only `.fogon/reviews/` changed after the approved one

Status: accepted (2026-12-09, by the Architect: the issue asks the Architect to pick one of its two options and record
it as a decision; no stack, framework, database, external service or production dependency is added, so D39 does
not apply)
Date: 2026-12-09
Issue: FOGO-188 (spec: `.fogon/specs/FOGO-188.md`). Amends the head rule of D76 (ADR 0017); recorded as D84.

## Context

D76 makes the CI gate check that the pull request's head equals the commit the Developer handed off, and The Pass
(the Chief of Staff, `roles/chief-of-staff/ROLE.md`, step 1) requires an `integration` verdict whose `head` equals the
pull request's head now. The CISO's `security_review` comes after `integration` and ends by committing its report,
`.fogon/reviews/<KEY>-security.md`, to the pull request's branch. That commit moves the head away from the head every
approval names:

- FOGO-187: the gate approved `8430c54`; the CISO's report commit `e793fc3` became the head. A later gate run
  rejected the issue for the head mismatch (rejection 1).
- FOGO-155: the Chief of Staff sent the issue back to `integration` for the new head; the gate rejected it for the
  head mismatch, its 3rd rejection, and the issue went to `blocked`.
- FOGO-173, FOGO-178, FOGO-180, FOGO-181, FOGO-186: The Pass stopped on the mismatch and the human had to check that
  the extra commit only touched `.fogon/reviews/`.

Facts that shape the choice:

1. Order of the gates (D77): `in_dev -> integration (CI gate) -> security_review (CISO) -> ready_for_human`. The
   `integration` verdict is written before the CISO runs, so it can never name a commit the CISO makes later.
2. The CI gate is a hook with no git write (FOGO-143 non-goal) and no LLM. Anything it checks must be a pure function
   of what GitHub returns.
3. GitHub's compare endpoint (`GET /repos/{o}/{r}/compare/{base}...{head}`) returns `status` (`ahead` when `base` is
   an ancestor of `head`) and the changed files of the whole range (up to 300), each with `filename` and, for a
   rename, `previous_filename`. One read decides "only `.fogon/reviews/` changed since the approved commit".
4. Nothing in Fogón's build, tests or CI reads `.fogon/reviews/`: `ci.yml` has no path filter, so CI still runs on a
   report commit, and the required checks still have to pass on it to merge.
5. The verdicts the brigade trusts are comments checked by author (FOGO-94, ADR 0017); the report file is a record
   for the human, not an input to any gate.

## Options considered

### 1. The CISO commits the report first and posts the verdict naming the head that includes it

- Pros: no code change; a role-file change only. The CISO's verdict and the pull request's head agree.
- Cons: it does not fix the problem. The `integration` verdict was written before the CISO ran (fact 1), so The Pass
  still sees `integration` head `8430c54` against pull request head `e793fc3`, and a gate re-run still compares the
  Developer's handoff with the new head (FOGO-155). Making it work needs a second change anyway: either the gate runs
  again after the CISO (one more CI wait per issue, and a CISO run that ends in `integration` instead of
  `ready_for_human`), or The Pass relaxes its head check, which is option 2. It also makes the CISO's verdict name a
  commit it did not review (its own report), which the human then has to reason about. It relies on an LLM following
  an ordering rule every time; it fails silently when it does not.

### 2. The head check accepts a later head when every commit after the approved one only touches `.fogon/reviews/` (chosen)

- Pros: deterministic: one GitHub read and a pure function in `fogon-core`, the same rule in the gate and at The Pass.
  It covers every case seen (gate re-entry after The Pass, The Pass itself) and any future review file (design
  reports, QA reports) without new ordering rules. No new gate run, no extra CI wait. Approvals keep naming the code
  they judged.
- Cons: one more GitHub read (`compareCommits`, contract 1.2.0) in the gate and one `gh api` call at The Pass. The
  rule must be written exactly once and fail closed (anything it cannot prove is a mismatch, as today). The Pass is
  run by an LLM, so there the rule is a fixed `gh api ... --jq` expression the role file gives verbatim, not code;
  the gate's version is code with tests.

### 3. Keep reports off the pull request's branch (comment only, or a separate branch)

Not in the issue's list; considered for completeness.

- Pros: the head never moves.
- Cons: changes where every review report lives (`.fogon/reviews/` in the merged history is how the human and later
  roles read past reviews) and the CISO's and QA's write permissions; a bigger, harder to reverse change than the
  problem needs.

## Decision

Option 2. The reviews-only rule (spec FOGO-188, "The reviews-only rule"): a pull request head `P` stands for an
approved head `A` when `P == A`, or when GitHub's compare of `A...P` says `status: ahead` and lists fewer than 300
files, every one of whose `filename` and `previous_filename` (when present) starts with `.fogon/reviews/`. Anything
else, including a compare that cannot be read whole, is a head mismatch as today.

- The CI gate applies it where it compares the handoff's `head` with the pull request's head, judges the required
  checks and the criteria logs on `P`, and names `P` in its verdict's `head`.
- The Pass applies it where it compares the `integration` verdict's `head` with the pull request's head, with the
  exact command the spec gives.
- The CISO keeps committing its report after its verdict, alone in its commit.

## Consequences

- D76's head rule gains an exception, recorded as D84 in `docs/DESIGN.md`. The verdict's meaning does not change.
- `fogon-core` gains a pure function for the rule and a `compare` read on the `Forge` port; `fogon-github` and the
  `gh api` stand-in of `fogon-agent-cli-emulator` implement `compareCommits` (contract `github.yaml` 1.2.0, additive).
- Anyone who can push to the branch can add a reviews-only commit after an approval without a new gate run. It
  cannot change code, tests or CI configuration, required checks must still pass on it to merge, and the human sees
  it in the pull request. The authoritative verdicts remain comments checked by author.
- Reversible: removing the exception restores today's strict equality; nothing persistent depends on it.
