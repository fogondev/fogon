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
