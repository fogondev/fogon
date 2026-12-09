# FOGO-174 design review (CISO)

Reviewed: branch `fogon/FOGO-174` at `c40847b` — `.fogon/specs/FOGO-172.md` revision 4 (sections "FOGO-174: routing
after a run ends", "Parts of the routing", "The rejection count", "Security", AC21 to AC29, "Parts and size"), the
descriptions of FOGO-174, FOGO-186, FOGO-187 and FOGO-177, my FOGO-172 design reviews 1 and 2, the contract's timeline
actor fields (1.9.0) and `check_move` on `develop`.

Result: **rejected** (1 blocking, 5 non-blocking). Rejection 1 of 3 at `design_review` for FOGO-174.

## Threat model (delta for this part)

FOGO-174 adds no write to Multica, so the assets at risk are the integrity of the routing record and the backstop it
is: routing's check of every move against the status history is the only control over code a role runs with
`MULTICA_TOKEN` (spec "Security": "the guard is not a boundary for code a role runs ... Routing's check ... is the
backstop"). Abuse cases: an illegal move that is never checked, a run recorded with an outcome that hides its moves,
starving the collector so no run is ever checked, and later parts writing from a decision FOGO-174 did not make.

Placement check after the split: F2 (floor write) and N2 (status and metadata keys) are in FOGO-186's description and
ACs; N3 and N2's note and assignee rows in FOGO-187; N3, N4 and N6's role part in FOGO-177; F1 in FOGO-174. Nothing
from design reviews 1 and 2 was dropped.

## Blocking findings

### F1. The record-only outcomes skip the move check, and in the normal handoff flow almost every moving run ends up `superseded`

Where: spec "When routing looks at a run" (the list "Recorded without any read or write": `cancelled`, `superseded`,
and also `unknown_agent`, `chief_of_staff_run`); "Never during an active run"; AC26; FOGO-174 description ("the
record-only outcomes ... superseded").

A run recorded `superseded` or `cancelled` gets no read, so the history activities in its window are never passed to
`check_move`. The newer run's window does not cover them. In this workflow a move into a handled status starts the next
handler's run right away, while the mover's run is ending. So at the first cycle after run A (the mover) ends, run B
(the next handler) is queued or running: A is skipped by the active-run check. When B ends, both are terminal in the
same cycle and A is recorded `superseded` with no read. That is exactly AC26 ("the older one recorded `superseded`").

Example: the Developer's code moves its issue `in_dev -> security_review` past the guard (skipping integration). The
CISO's run starts. When it ends, the Developer's run is `superseded` and the illegal move is never checked; AC25 passes
only because its test has no second run. The same holds for a run that makes an illegal move and is then `cancelled`
(the move already happened), for moves by an agent that is not in the state (`unknown_agent`), and for the Chief of
Staff's own code (`chief_of_staff_run`; M5 binds its model, not its code).

Impact: the backstop the whole spec relies on for code past the guard (F1 of design review 1, AC25, AC32) does not run
on the main path. This was already in revision 2, which I approved; I missed it there.

Expected fix:
- The move check is a fact about the history, independent of later runs and of the run's outcome. Run it for every
  terminal run of a routed project, whatever its record-only class, before the class is applied: any refused move
  makes the row `illegal_move`. `superseded`, `cancelled`, `unknown_agent`, `self_routed` and `chief_of_staff_run` only
  mean "R1 to R4 do not apply". (`ci-gate` and the Chief of Staff's moves are checked as their roles.)
- The active-run check gates writes and the R1 to R4 outcome, not the move check: the history of a closed window does
  not change. Either check the moves of a terminal run while another run is active, or keep the wait but still check
  the moves before recording `superseded`.
- Preferably, check moves per history activity rather than per run window: every `status_changed` activity with an
  agent actor after the watermark is checked once, as its actor's role (an agent with no role: refused). This also
  covers moves made by code after `completed_at`, which no run window contains. If you keep per-window checking,
  state why an agent-actor move outside every window cannot happen (run token lifetime) or record it as
  `illegal_move`.
- ACs: (a) AC25 with a second run of the issue that starts during the first and ends later: the first run is
  `illegal_move`, not `superseded`; (b) a run that made an illegal move and was then cancelled: `illegal_move`;
  (c) a move in the window by an agent id that is not a brigade role: `illegal_move`.

## Non-blocking findings (checked at security_review)

- N1. Starvation of the 20-run cap. "At most 20 per cycle, oldest first" plus "looked at again next cycle" for runs
  skipped by an active run, a failed read or a truncated timeline means 20 such runs at the head can stop routing for
  every other issue (a queued run that never starts, or a timeline a role's code flooded with status changes). The cap
  must count runs recorded, not runs looked at; a skipped run does not stop later ones; `last_error` names each. Test:
  21 runs where the oldest 20 are skipped still record the 21st.
- N2. Read-only by construction. FOGO-174's use case should depend on a port trait with read operations only
  (`listIssueRuns`, `getIssue`, timeline, comments), so "no write to Multica" is enforced by the compiler, not by a
  branch. An emulator test asserts no write request reaches it across AC24 to AC28.
- N3. Carry to FOGO-186 (lesson from validation/execution splits): the write path should accept only a decision value
  that the pure `route` alone can build (no public constructor), so no caller can hand the writer a status or key that
  did not come from the decision and the allow-list.
- N4. N6 of design review 2, routing part: the spec says a move out of `blocked` by an agent other than the Chief of
  Staff is an `illegal_move` (FOGO-174), but no AC tests it. Add it as a core test of the move check (history `blocked
  -> security_review` by the Developer's agent in the window: `illegal_move`).
- N5. F2 floor gap between parts. With FOGO-178 (roles stop writing `fogon_rejects_*`) live before FOGO-186, no one
  writes the floor and `agent_moved` rows are final, so D19 rests on the verdict count alone in that interval. The
  rebuilt count catches up at the next send-back after FOGO-186, so this is temporary. Stating it in the spec as an
  accepted interim gap (or ordering FOGO-178's role-text change after FOGO-186) is enough. Also: FOGO-187's description
  says `part "FOGO-183"`, which should be "FOGO-187".

## Size

The fix should not add much: the move check already exists in the decision; the change is that it runs before the
record-only classes instead of after them (or per activity with a second watermark). Still close to the guideline.

## Scanners

Not applicable at design review (no code). CI scanners are checked at security_review.

---

# Design review 2 (revision 5, `26685bb`)

Result: **rejected** (1 blocking, 3 non-blocking). Rejection 2 of 3 at `design_review` for FOGO-174.

## Review 1 findings

| Finding | Status | Where it is now |
|---|---|---|
| F1 | fixed | "The move check": one row per `status_changed` activity after the watermark, as its actor's role, independent of run classes and active runs; unknown or missing actor is `illegal_move`; moves after `completed_at` checked. FOGO-186 takes `illegal_move` first. AC25 to AC25e. |
| N1 | fixed | 40-issue queue, failing issue to the back (AC25h); run cap counts recorded runs (AC26b, FOGO-186). |
| N2 | fixed | Read-only port, emulator no-write test (AC25g). |
| N3 | fixed | Sealed write plan in FOGO-186 (AC29b). |
| N4 | fixed | AC25f. |
| N5 | accepted | Interim floor gap stated in "Parts of the routing"; FOGO-187 typo fixed. |

All four issue descriptions match the spec (FOGO-174, FOGO-186, FOGO-187, FOGO-177 checked).

## Blocking finding

### F2. The after-the-fact check reads comment text the actor can still edit

Where: spec "The move check" ("messages and the count cut at its time"); "Facts" (`messages`); contract
`listIssueComments` (reads only `author_type`, `author_id`, `content`, `created_at`).

The guard reads the thread at the moment of the move, so an edit made before the move is the same as posting a new
message. The move check reads the thread later, in a cycle after the move, and cuts messages by `created_at` only. A
comment's text can be changed after it was created (comments carry a `revision`), and the contract reads no edit time.
Code that moved the issue past the guard holds the same token. Before the next cycle it can edit an older comment of
its own (created after `entered(S)`, before the move) so that it carries a matching handoff or verdict header. The cut
at time T then shows a message that did not exist at T, and `check_move` records `allowed`. The same edit (or a
delete) changes `count(G)` as of T.

Impact: the backstop for code past the guard can be turned from `illegal_move` into `allowed` by the actor it checks,
which is the case it exists for. "What a sandboxed agent can write is attacker input."

Expected fix:
- Verify with the server source (`x-fogon-verify`) whether a comment can be edited, by whom, and which field records
  it (`updated_at`, `revision`, an edit activity in the timeline).
- In the move check, a message counts at T only if it was not changed after T: `created_at < T` and its last edit time
  `<= T`. If the server exposes no edit time, a comment with `revision > 1` never counts for the move check (fail
  closed: `illegal_move`, the Chief of Staff decides). Deletes only remove messages, so they can only cause a false
  `illegal_move`, never an `allowed`; state that.
- Contract: add the field to `listIssueComments`'s read set.
- AC: an illegal move followed by an edit of an earlier comment by the same agent into a matching handoff, before the
  next cycle: `illegal_move`.

## Non-blocking findings (checked at security_review or in the named part)

- N6. A permanently unreadable issue is silent. An issue whose timeline is truncated (2,000 activities, which code
  past the guard can produce) stays in `routing_queue` forever, its moves never get rows and FOGO-186 never decides
  its runs. Only `last_error` shows it. Expected: an issue that has failed its read for N consecutive cycles is
  escalated once by FOGO-177 ("move check cannot read <KEY>"). Put it in FOGO-177's description and ACs; I will
  check it there.
- N7. Non-agent, non-member actors. If the server records moves by a system actor (automation, PR merge), they are
  `illegal_move` ("unknown actor"). Fail closed is right; the Developer lists the actor types the server can return
  (`x-fogon-verify` already open for actor fields) so the Chief of Staff is not woken for routine system moves by
  surprise.
- N8. Edits and deletes of verdicts also lower `from_verdicts` for the guard's D19 count (FOGO-180, merged) and for
  routing. The floor is the control, and N5 already accepts its interim gap; record that the gap covers edited and
  deleted verdicts too, and in FOGO-186 count a rejected verdict by its first revision when the server exposes it.

## Scanners

Not applicable at design review (no code).

---

# Design review 3 (revision 6, `c2752ea`; contract 1.10.0)

Result: **approved** (0 blocking, 3 new non-blocking).

## Review 2 findings

| Finding | Status | Where it is now |
|---|---|---|
| F2 | fixed | "Edited comments": a comment counts at T only if created before T and not changed after T (`updated_at`, else `revision` 1, else nothing counts); a handler comment changed after T counts as a rejection; deletes can only refuse, except the count (floor). Contract 1.10.0 `Comment.updated_at`/`revision` with `x-fogon-verify` and no fallback. AC25i, AC25j. FOGO-174 description. |
| N6 | fixed | `routing_queue.failures`; FOGO-177 escalates at 5 (AC35c, FOGO-177 description). |
| N7 | fixed | Actor types other than `member`/`agent` are `illegal_move`; actor types listed before coding. |
| N8 | fixed | Interim gap covers edited and deleted verdicts; FOGO-186 counts by first revision (FOGO-186 description). |

Each placement checked against the issue descriptions of FOGO-174, FOGO-186 and FOGO-177.

## New non-blocking findings (checked at security_review)

- N9. Equal timestamps. Use `updated_at < T` (strict), compared at the server's full precision, so an edit in the same
  instant as the move is treated as after it (fail closed). AC25j should include the equal case.
- N10. What bumps `updated_at`. If resolving a thread, reactions or other non-content changes bump it, honest moves
  become `illegal_move` (noise for the Chief of Staff, not a bypass). The Developer reports what sets it as part of the
  `x-fogon-verify`; if it is not content-only, say so in the PR and prefer `revision` when that one is content-only.
- N11. For FOGO-186 (carry-over): R2 and R3 read the run's message after the run ended, so the same edit cut applies
  at `completed_at` (a message edited after the run does not count, a handler verdict edited after the run counts as a
  rejection). I will check it at FOGO-186's design review.

## Scanners

Not applicable at design review (no code). CI scanners are checked at security_review.
