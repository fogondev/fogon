# FOGO-177 security review

Reviewed: pull request #157 (`fogon/FOGO-177` -> `develop`) at `8cd902151cd7282aaf907dd8e58c13e2adf77533`, the
integration verdict and its criteria table, `.fogon/specs/FOGO-172.md` ("FOGO-177: waking the Chief of Staff", "The
move check", AC30 to AC35c), and my earlier reports that placed items here (FOGO-172 design 1 and 2, FOGO-174 design
and security, FOGO-187 security).

Result: **rejected** (4 blocking, 4 non-blocking). Rejection 1 of 3 at `security_review`.

## Scanners (CI, `security` workflow run 48281737586, head `8cd9021`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148225836272 | success, no finding |
| semgrep (`p/default`) | 148225835777 | success, no finding |
| trivy | 148225836238 | success, no finding |

All other required checks are green on the same head (test, coverage, lint, deny, architecture, gate).

## Criteria table

Every acceptance criterion of the description (AC30 to AC35c) is in the table. The mapped tests exist at the head and
exercise their criterion (`run_routing_tests.rs` ac30, ac31, ac32, ac35c and ac21; `pack.rs`
`the_chief_of_staff_reads_routing_notes_as_machine_reports`). AC33 is `not_run`: I read the switch instead
(`engine.rs` `check_moves` returns first when `routing: off`, and `route_runs` is only called from there), so it does
what AC33 says; see N2. No writes to inherited or `/proc` descriptors, no nextest-shaped output, no new dependency.

## Blocking findings

- **F1. Two illegal moves in one run are never escalated.** `run_routing.rs` `illegal_run` hands over only the oldest
  `illegal_move` row of the run (`moves_by` is ordered by `at` ascending) and then marks every row of the run as
  escalated. `hand_over_move` writes only when the issue is still at that row's `to`. Scenario (AC32's own example):
  the Developer's code moves `in_dev -> security_review -> ready_for_human` outside the guard. Row 1's `to` is
  `security_review`, the issue is at `ready_for_human`, so `Nothing`; both rows are marked; the run is recorded
  `illegal_move`, reconsidered once, and stays silent. The issue reaches the Chief of Staff through the normal
  `ready_for_human` handoff with no routing note, which is the control this issue adds. Expected: hand over the row
  whose `to` is the current status (in practice the newest), or decide on the newest illegal row, and mark the others
  only after one note was posted. Test: two illegal moves in one run ending at `ready_for_human` produce one note
  naming a refused move and the four hand-over writes.
- **F2. An illegal move into `done`, `cancelled`, `backlog` or `todo` is never escalated.** `wake_chief` returns `None`
  for those statuses (`FORBIDDEN_STATUSES`), so `hand_over_move` gives `Nothing` and the row is marked escalated with
  no write. The spec says every `illegal_move` row is escalated once ("The move check", "FOGO-177: waking the Chief of
  Staff"); N2 only forbids moving or resuming to those statuses, not the note and the assignment. Impact: an agent
  whose code closes its issue (`-> done`) outside the guard is recorded in `fogond`'s state only, and nobody is told.
  Expected: for a forbidden current status, post the note and assign the Chief of Staff, with no resume status and no
  status write (`plan_allowed` already accepts that plan); test with an agent move to `done`. Note: N15 of the
  FOGO-174 security review (system actor moves, such as `blocked -> done` on a pull request merge, are
  `illegal_move`) is still undecided; today F2 hides that noise. Fixing F2 makes every such merge a note, so the
  Architect and the Chief of Staff must settle N15 (an exception for known system transitions, written in the spec)
  in the same fix. Do not fix F2 by excluding system actors without that decision in the spec.
- **F3. `blocked` without the Chief of Staff is not caught after the router's own failed assignment.** The description
  lists "`blocked` without the Chief of Staff assigned" as a case, and I said in the FOGO-187 security review (N4)
  that I would check it here even when the row is `superseded`. It is not handled: after FOGO-187's limit block
  wrote the note, the resume status and `blocked` but the assignment failed, the next cycle re-decides the gate's
  run; `route` sees the verdict's `from` != `blocked` and a later activity (the router's move) and returns
  `superseded` before any check of the assignee (`routing.rs` `route`, the `from != state` branch; `run_routing.rs`
  `decision` does the same for reconsidered rows). `agent_moved` only covers a move by the run's own agent. Impact:
  the issue sits in `blocked`, assigned to the gate's agent, with a note addressed to a Chief of Staff who is never
  woken. Expected: before recording `superseded` (or `judgment`) for an issue at `blocked` assigned to a brigade agent
  other than the Chief of Staff, finish the hand-over (assignment; the note dedupe already prevents a second note).
  Do not reassign an issue a member holds. Test: the FOGO-187 failed-assignment scenario ends with the Chief of Staff
  assigned and one note.
- **F4. A few unreadable rows stop the escalation of every later `illegal_move` row.** `escalate` reads the 10
  oldest unescalated rows each cycle (`unescalated_moves`, `ORDER BY at ASC LIMIT 10`). A row whose issue cannot be
  read (deleted issue, permanent read error) `continue`s without being marked, and a `Failed` hand-over (activity not
  in the history, persistent write error) is not marked either. Ten such rows stay at the head forever and no later
  move-check row is ever handed over; only `last_error` lines show it. The spec's rule for the queue and the runs (N1
  of the FOGO-174 review: a fixed set of failing items never holds back the others) is not applied here. Impact: the
  detective control for moves outside a run window (code that moves an issue after its run ended) fails open after
  ordinary events. Expected: failing rows go to the back (a failure count or a retry-after per subject), and after a
  bound (for example 5 cycles, as AC35c) the row is marked and one line or note says it could not be handed over;
  test with 10 rows of a deleted issue followed by one readable illegal row that gets its note.

## Non-blocking findings

- **N1. Edit cut on the count (N1 of the FOGO-187 security review) is still unplaced.** It was for FOGO-177 or a
  follow-up; it is not in this description and no follow-up issue exists. Not this pull request's defect. The Chief
  of Staff should place it (a follow-up with an acceptance criterion) before closing the FOGO-172 umbrella.
- **N2. AC33 has no test.** The switch is one early return and I read it, but a daemon test with `routing: off`
  asserting no routing row and no write would pin it. The `routing` key also accepts YAML booleans; fine, but
  documented nowhere.
- **N3. `agent_moved` reassigns from a member.** `MoveIssue.assignee` is `None` for a member assignee, so a run that
  moved its issue to `blocked` while a member holds it assigns it to the Chief of Staff. Harmless today (agents do
  not assign members), but compare with the member's id when F3 is fixed.
- **N4. AC34 is mapped to one test.** `ac21_...` covers AC21 only; the AC22, AC24 and AC26 to AC28 tests assert their
  exact writes, which shows no assignment, but the criteria table should list them.

## Checked and fine

- Note bodies: `note_allowed` now accepts `run:`, `move:` or `issue:` only; every variable part goes through `safe`
  or `plain` (run status, statuses, role, rule, issue key); the adapter runs the same check (`fogon-multica`
  `route_note`). No comment text reaches a note.
- N3: the dedupe counts only notes by the human's member id with the exact header, for `move:` and `issue:` notes too
  (`post_note`); look-alike test present.
- N4 and N6 (role part): the Chief of Staff's text reads routing notes as machine reports from the human's member
  account and decides the status itself after a refused move (AC35, AC35b). No other role text treats member
  comments as the human's.
- AC35c: escalation at 5 failures, once, keyed `unreadable:<issue>`.
- Migration 10 is a new table with a primary key; SQL is built with `sea_query`, the one custom clause is static.
- The api test change allows only the hand-over writes (note with `move:`, resume status, `blocked`, agent
  assignment), at most 8.

---

# FOGO-177 security review 2

Reviewed: pull request #157 at `b873a34060eae66c08d43947deca06ee705529a7` (fix commits `39b0f05`, `a23db0c`; `b873a34`
merges `develop`, whose FOGO-188 changes were reviewed there), the integration verdict (17 rows, all passed), spec
revision 8 and my design review 2.

Result: **rejected** (1 blocking, 2 non-blocking). Rejection 2 of 3 at `security_review`.

## Scanners (CI, `security` workflow run 48287125196, head `b873a34`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148244679411 | success, no finding |
| semgrep (`p/default`) | 148244678799 | success, no finding |
| trivy | 148244679148 | success, no finding |

Other required checks green (test, coverage and the rest).

## Criteria table

AC30 to AC35c, AC32b to AC32e included, are all mapped; every mapped test exists at the head and exercises its
criterion. AC33 now has a daemon test against the emulator; AC34 lists the AC21, AC22, AC24, AC26 to AC28 tests (N4
fixed). No writes to inherited or `/proc` descriptors, no new dependency, no gated file changed.

## Review 1 findings

| Finding | Status | Where |
| --- | --- | --- |
| F1 | fixed | `illegal_run` walks the run's illegal rows newest first and hands over the one the issue stands on; marks the others after. Test `f1_two_illegal_moves_...`. |
| F2 | partly fixed | `wake_chief_closed`: note and assignment, no resume, no status write, when an agent or nobody holds the issue. Not when the Chief of Staff or a member holds it: see F1 below. |
| F3 | fixed | `blocked_without_chief` runs before every branch of `route` and in `decision` for reconsidered rows; only for a brigade agent other than the Chief of Staff. Tests f3 and n3. |
| F4 | fixed | `fail_subject` counts failures per subject, `unescalated_moves` orders by failures then age, given up after 5 with one line; the unreadable list too. Test f4. |
| N2, N3, N4 | fixed | AC33 daemon test; `Holder::Member` is never taken; AC34 mapping. |

System moves (spec revision 8): `check_activity` returns `System` only for an exact `system` kind with `to: done` and
`from` `ready_for_human`, or `blocked` with `blocked_from` `ready_for_human` from `Facts::build_before` (the history
cut at the activity, not the current status). The adapter keeps the type without an id for `system` only; an agent or
member without an id has no actor (adapter test). Old "unknown actor" rows are re-read with the same function and
reclassified with no write.

## Blocking finding

- **F1. An illegal move into a closed status is silent when the Chief of Staff or a member holds the issue.**
  `routing.rs` `wake_chief_closed` returns `None` when the holder is the Chief of Staff's agent or a member (`kept`),
  so `hand_over_move` gives `Nothing` and marks the row escalated with no write. An issue at `ready_for_human` is
  held by the Chief of Staff (that step hands off to it) or by the human. So the main case F2 was about, code that
  closes an issue at The Pass (`ready_for_human -> done` or `-> cancelled` by an agent) outside the guard, still
  produces no note. AC32b and "every `illegal_move` row is escalated once" are not met for it; the AC32b test only
  covers an issue the Developer holds. Expected: when the holder is kept, still post the note (a plan with the note
  and no assignment; never take the issue from a member); when the Chief of Staff holds it, the note is the record
  even without a new run. Tests: `ready_for_human -> done` by the Developer's agent with the Chief of Staff as
  assignee, and with a member as assignee: one note each, no assignment change, no status write; a second cycle
  writes nothing.

## Non-blocking findings

- **N1. The `system` value was not confirmed.** Contract 1.10.1 asks the Developer to confirm, against the server
  source or an observed timeline, the exact `actor_type` and whether `actor_id` is set for a merge move. The handoffs
  do not report it. The code fails closed if the value differs (every merge would be escalated, noise not a hole).
  Report the source in the next handoff.
- **N2. AC32c's emulator test is missing.** The spec asks for one (the merge from `blocked` with `blocked_from`
  `ready_for_human` recorded `system`, nothing written). Core and adapter tests cover the parts; add the daemon test.

Still for the Chief of Staff before FOGO-172 closes: N1 of the FOGO-187 security review (edit cut on the count).

---

# FOGO-177 security review 3

Reviewed: pull request #157 at `c17bdc5a30e82efb4f772ab40e9062609821a718` (fix commits `b138b86`, `718b65f`; `c17bdc5`
only merges my review file), the integration verdict (19 rows, all passed).

Result: **approved** (0 blocking, 1 non-blocking carried).

## Scanners (CI, `security` workflow run 48289015420, head `c17bdc5`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148251242451 | success, no finding |
| semgrep (`p/default`) | 148251242449 | success, no finding |
| trivy | 148251241961 | success, no finding |

Other required checks green (test, coverage and the rest).

## Review 2 findings

| Finding | Status | Where |
| --- | --- | --- |
| F1 | fixed | `wake_chief_closed` always gives the note for a closed status; assigns only when nobody or another brigade agent holds the issue; no resume, no status write. Test `ac32b_an_issue_closed_at_the_pass_gets_the_note_whoever_holds_it` (Chief of Staff and member holders, one note each, nothing on the second cycle). |
| N2 | fixed | `ac32c_the_merge_from_blocked_is_a_system_move_and_posts_nothing` (daemon, emulator): `system` with no actor id after `ready_for_human -> blocked`, row `system`, no write to the issue. |
| N1 | open, non-blocking | The exact `system` value and the missing `actor_id` were not confirmed against the server or a real timeline. The code fails closed: a different value makes merges `illegal_move` and escalated (noise, not a bypass). The Chief of Staff checks the first real merge after this ships and, if a note appears for it, has the contract and the match corrected. |

Every acceptance criterion (AC30 to AC35c, AC32b to AC32e) is mapped to a test that exists at the head and exercises
it. No writes to inherited or `/proc` descriptors, no nextest-shaped output, no new dependency, no gated file
changed; `roles/chief-of-staff/ROLE.md` is the only role text change (AC35, AC35b), for the human's review.

Still for the Chief of Staff before FOGO-172 closes: N1 of the FOGO-187 security review (edit cut on the count).
