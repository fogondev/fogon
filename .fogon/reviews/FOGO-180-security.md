# FOGO-180 security review

## Review 2 (PR #150, head 29d9ae837158eea8e77874b6f0e0c56b88c99e7c): approved

- Integration verdict (ci-gate, approved, same head): AC8, AC9, AC9b mapped, all PASS; the mapped tests are unchanged
  except AC9b, which now expects "no actor, no reset" (N1).
- Delta since review 1 (`git diff d440e65 29d9ae8`): only `facts.rs` `resets()`, `tests.rs`, and this report.
- F1 fixed: `resets()` takes the first move out of `blocked` after each `G -> blocked` (`min_by_key`), and that move
  counts only if its actor is a member or the Chief of Staff's agent; an unrelated later unblock no longer resets G.
  New test `an_unrelated_unblock_does_not_reset_another_gates_count` covers both the refused and the reset sequence.
- N1 fixed: `is_some_and`, so a move with no actor resets nothing (fail closed, N9).
- Scanners (CI `security` run 48247341339, head 29d9ae8): gitleaks pass (job 148108972820), semgrep pass
  (148108972621), trivy pass (148108972226). Other required checks (lint, test, coverage, deny, architecture, gate)
  pass. No new dependency.
- Blocking findings: none. Non-blocking: none open.

## Review 1 (PR #150, head d440e65996dda8a2897b1ee67d3895ed3e8981f2): rejected

Result: **rejected** (1 blocking, 1 non-blocking). Reject count: 1 of 3.

## Inputs

- Integration verdict (ci-gate, approved, same head): AC8, AC9, AC9b mapped, all PASS. Every acceptance criterion of
  FOGO-180 (AC8, AC9, AC9b) is in the table. The three mapped tests exist at the head in
  `crates/fogon-core/src/workflow/domain/transitions/tests.rs` (lines 319, 377, 442) and exercise their criteria through
  `check_move` / `Facts::build`. No writes to inherited or `/proc` descriptors, no faked nextest output.
- Spec `.fogon/specs/FOGO-172.md` ("The rejection count", M3, M5, M7), F2 and N6.

## Scanners (CI, `security` workflow run 48246167643, head d440e65)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 148105078815 | pass |
| semgrep (p/default) | 148105078853 | pass |
| trivy | 148105078510 | pass |

Other required checks (lint, test, coverage, deny, architecture, gate) pass. No new dependency.

## What was checked by hand

- M3: refused at `count(S) >= limit` with the spec's message; the count includes the verdict just posted; verdicts are
  only the handler agent's (members are dropped in `message_of`, AC12); metadata is a floor, junk counts as the limit.
- M5: back-resume only for a gate, only when the handler's newest message in the visit before the block is a rejected
  verdict of that gate, and only to `back(from, K)`.
- M7: CISO approval in the visit (`entered` or the pre-block visit) must carry `head:` equal to the newest approved
  integration verdict by the integration handler (or DevOps's `infra -> security_review` handoff when `K` is
  infrastructure, `K` trusted only on a Chief-created sub-issue). Missing head on either side refuses.
- The ci-gate count (`count()`) is unchanged; `count_with` only parametrises the fallback.

## Findings

### F1 (blocking): a reset point at gate G is taken from any later unblock, not from the one that ended the block at G

- Where: `crates/fogon-core/src/workflow/domain/transitions/facts.rs`, `resets()` (lines ~133-155).
- Issue: for each `G -> blocked` activity, the code takes the **newest** allowed move out of `blocked` anywhere after it.
  So once an issue has been blocked at a gate once, every later unblock of an unrelated block resets that gate's count.
  Example: `security_review -> blocked` (t150), Chief resumes `blocked -> in_dev` (t200), later the Developer blocks
  with a question at `in_dev` (`in_dev -> blocked`, t300) and the Chief resumes it (t350): `resets["security_review"]`
  becomes t350 and all CISO rejections between t200 and t350 stop counting. A Developer question block is routine and
  the Developer can trigger it at will (M4), so after the first block at a gate the D19 limit on that gate erodes
  without the Chief ever deciding on that gate's loop. Because routing will write the rebuilt count as the floor
  (FOGO-174, F2), the metadata does not catch it either.
- Fix: the reset point of a block at G is the **first** move out of `blocked` after that `G -> blocked` activity (the
  move that ended that block), counted only if its actor is a member or the Chief of Staff's agent (N6); `resets[G]` is
  the newest such point over G's blocks. Add a test with the sequence above that keeps the earlier rejections counted
  (the move ending a block at another status resets nothing for G).

### N1 (non-blocking): a single status change with no actor still resets the count

- Where: `facts.rs` `resets()` `is_none_or` plus `moves.rs` lines 91-97 and 160 (only a timeline with **no** actor on
  every change is an error); the test at `tests.rs:464` pins "no actors -> reset".
- Issue: N9 says there is no fallback when actors are missing, but a row with a missing or empty `actor_id` maps to
  `actor: None`, which counts as an allowed reset. Not agent-controllable today as far as I can see, but it is
  fail-open on the control that limits loops.
- Suggestion: treat `actor: None` as "not a reset" (fail closed), and change the test accordingly.

## Expected for the next review

F1 fixed with its test; N1 at the Developer's discretion.
