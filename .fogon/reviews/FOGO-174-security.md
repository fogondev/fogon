# FOGO-174 security review (CISO)

Reviewed: pull request #154, head `704f27234a22683daffa7426bb2a3f873391e65c` (base `develop`), against spec
`.fogon/specs/FOGO-172.md` revision 6, contract 1.10.0, and the design review `.fogon/reviews/FOGO-174-design.md`
(F1, F2, N1 to N11). Integration verdict: approved on the same head, criteria 8 passed, 2 not run.

Result: **rejected** (1 blocking, 7 non-blocking). Rejection 1 of 3 at `security_review`.

## Scanners (CI, `security` workflow, run 48258877758, head `704f272`)

| Scanner | Outcome |
|---|---|
| gitleaks | success |
| semgrep (`p/default`) | success |
| trivy | success |

The other required checks (architecture, coverage, deny, lint, test, gate and the web jobs) are green on the same head.

## Criteria table

Every acceptance criterion of FOGO-174 (AC25, AC25b to AC25j) is in the table. I read each mapped test at the head:

| AC | Test | Exercises it |
|---|---|---|
| AC25 | core `ac25_the_observed_status_decides_not_the_message_claim`; emulator activity 11 | yes |
| AC25b | not run | the check has no run-state input (code read, see below) |
| AC25c | not run | same; runs feed the queue only through `completed_at` |
| AC25d | core test; emulator activity 13 | yes |
| AC25e | emulator `ac25_the_move_check_judges_every_agent_move_and_never_writes` | partly: no move by the run's agent after `completed_at` (N13) |
| AC25f | core `ac25f_leaving_blocked_is_illegal_...` | yes |
| AC25g | emulator test, asserts no non-GET request reached the emulator over three cycles | yes |
| AC25h | application `ac25h_a_failing_set_of_40_never_holds_back_the_41st` | yes |
| AC25i | core test and emulator issues 9 and 10 (edited after the move: `illegal_move`; before: `allowed`) | yes |
| AC25j | core tests (cut, fail-closed count) | yes |

No test writes to inherited or `/proc` descriptors or prints nextest-shaped lines.

## Review against the threat model

- Read-only by construction (N2): `check_moves` takes `&dyn MoveSource` (reads only) and `&dyn RoutingStore`
  (`fogond`'s state). The engine calls it only after a successful, non-baseline cycle. Confirmed.
- Every activity, independent of runs (F1): `rows_of` checks every activity after the watermark. The engine queues the
  issue of any run with a `completed_at` and any issue whose status changed. No run class or active run is read. This
  is why AC25b and AC25c hold without a run-state test; I accept the `not_run` with this reason, and their run-row
  halves are FOGO-186's ACs.
- Unknown actor (N7): no actor, `AuthorKind::Other` (`system`) or an agent with no role all give
  `Illegal("unknown actor")`. Fail closed, as specified.
- Edited comments (F2): `Facts::build_before` keeps a comment only if `at < T` and (`updated_at <= T`, else
  `revision == 1`, else never). Agent comments changed after T go to `edited`, and `rejections` adds the gate
  handler's to the count after the reset point. The facts use the history before the activity and the status it left.
- Bound (N1, lesson e6): `queued` is `ORDER BY rowid LIMIT 40`; `fail` deletes and re-inserts the row (back of the
  queue, `failures + 1`); `finish` inserts rows with `ON CONFLICT DO NOTHING` (a row is final) and removes the issue
  in the same transaction. A truncated history or a failed read gives `None`, so it is never decided.
- `last_error` carries the issue key and fixed text only; no token or comment text.

## Blocking finding

### F1. Compiled Python bytecode committed into `scripts/` (a gate path DevOps owns)

Where: commit `704f272`, 10 new files: `scripts/__pycache__/*.cpython-314.pyc` (3) and
`scripts/desktop/__pycache__/*.cpython-314.pyc` (7).

Impact: `scripts/` holds the architecture check and the desktop gate checks that CI runs as required checks. It belongs
to DevOps (`.fogon/scope.md`), and the Developer's change has no reason to touch it. The files are binary, so nobody
can review them in the pull request. Today they are timestamp-validated bytecode (flags 0), so CPython recompiles from
source on a fresh checkout. They are not loaded now, but they are opaque code sitting next to the gate's sources: a
later hash-unchecked `.pyc` would run in place of the reviewed source. They are also build output: they appeared
because running `make check` writes them and `.gitignore` does not list `__pycache__`.

Expected fix: remove the 10 files from the branch (`git rm --cached`), and check that the diff touches nothing else
under `scripts/`. The `.gitignore` entry is DevOps's (N12).

## Non-blocking findings

- N9 (design review 3): the edit cut is `updated_at <= T` (`facts.rs`, `settled`), at millisecond precision. An edit in
  the same millisecond as the move counts. Make it strict (`<`) and add the equal case to AC25j while you are on the
  branch.
- N10 (design review 3): the PR reports that `updated_at` equals `created_at` when a comment was never edited. It does
  not say whether resolving a thread or other non-content actions bump it. If they do, it only causes false
  `illegal_move` rows. Say so in the PR when known.
- N15. System moves are `illegal_move`. The Developer saw `system` actors moving issues (`blocked -> done` on a pull
  request merge). As specified, these are `illegal_move` and FOGO-177 will escalate them. This needs a decision before
  FOGO-177 is built (an exception limited to known system transitions, or accepting the noise). It is for the
  Architect and the Chief of Staff, not this pull request.
- N12. `.gitignore` lacks `__pycache__/` and `*.pyc`. This is for DevOps, so F1 cannot happen again.
- N13. AC25e: no test has a move by the run's own agent after its `completed_at` (the emulator's moves are at
  `completed_at` or by other actors). The code has no run window, so the behavior holds. A seed entry at
  `later + 3 * SECOND` by agent `0xc` would pin it.
- N14. The queue cursor filter is strict (`completed_at > cursor`). A run that completes in the same millisecond as the
  cursor but shows up a cycle later is not queued from the runs. `enqueue` is idempotent, so `>=` costs nothing. The
  issue is still caught by a status change or its next run.

## Design-review notes for other parts (still open)

- N11 of design review 3 (the edit cut at `completed_at` for R2 and R3): FOGO-186's design review.
- N6 (escalation of an unreadable issue): FOGO-177, AC35c.

---

# Security review 2 (head `8481dcbff4885fb907e14fc9189b6d58e3b2e733`)

Result: **approved** (0 blocking). Integration verdict: approved on the same head (8 passed, 2 not run: AC25b and
AC25c, accepted in review 1 because the check has no run-state input).

## Scanners (CI, `security` workflow, run 48260684660, head `8481dcb`)

| Scanner | Outcome |
|---|---|
| gitleaks | success |
| semgrep (`p/default`) | success |
| trivy | success |

Required checks architecture, coverage, deny, lint, test, gate, biome-rules and changes are green on the same head. The
web jobs were skipped because no web path changed.

## Review 1 findings

| Finding | Status | Evidence |
|---|---|---|
| F1 | fixed | `8481dcb` deletes the 10 `.pyc` files; no file under `scripts/` at the head is a `.pyc`, and the branch diff against the base touches nothing under `scripts/`. |
| N9 | fixed | `facts.rs` `settled`: `edit < moved.at`; AC25i asserts an edit at the move's instant does not count. |
| N10 | open, accepted | Not verified against the server; the effect can only be extra `illegal_move` rows. |
| N12 | open, for DevOps | `.gitignore` should list `__pycache__/` and `*.pyc`. |
| N13 | fixed | Emulator seed move 14 by the run's own agent after `completed_at`; its row is asserted. |
| N14 | fixed | `completed_at >= cursor`; core test for a run that ended at the cursor. |
| N15 | open, for the Architect and the Chief of Staff | System actor moves are `illegal_move`; decide before FOGO-177. |

The delta since review 1 is these fixes only (5 source and test files, plus the deleted bytecode). Nothing else changed.

Still open for other parts: N11 of design review 3 (edit cut at `completed_at`) at FOGO-186's design review; N6
(unreadable issue escalation) in FOGO-177, AC35c.
