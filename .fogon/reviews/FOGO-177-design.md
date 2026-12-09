# FOGO-177 design review (spec FOGO-172 revision 7)

Reviewed: branch `fogon/FOGO-177` at `e684449`: `.fogon/specs/FOGO-172.md` revision 7 ("System moves", "FOGO-177:
waking the Chief of Staff", "Security", AC32b to AC32e, "Parts and size"), `.fogon/contracts/multica.yaml` 1.10.1,
the FOGO-177 description, my FOGO-177 security review and the FOGO-174 and FOGO-187 security reviews. Also read:
the role texts on how a pull request is linked to an issue (Chief of Staff step 6), and the `develop` branch rules.

Result: **rejected** (1 blocking, 3 non-blocking). Rejection 1 of 3 at `design_review` for FOGO-177.

## Threat model of the change

- Asset: the routing note, which is the only signal that an issue left the workflow outside the rules.
- New trust: a timeline activity with `actor_type: system`, `to: done`, `from` `ready_for_human` or `blocked` is
  recorded `system` and never escalated. The actor type is written by Multica, which an agent token cannot forge
  (FOGO-173's `x-fogon-verify`). But the agent can steer what makes Multica write that move:
  - the status the issue is at when a merge happens: any role may move an issue to `blocked` (M4);
  - which pull requests are linked to an issue: the link is the issue key in a pull request's branch or title (Chief
    of Staff role, step 6), and any role with `gh` can edit a pull request title.
- The merge itself needs a human on this repository (`develop`: 1 approving review, last-push approval). That keeps
  the merge the human's act here; it is a setting of this repository, not something Fogón enforces.

## Blocking finding

- **F1. `blocked -> done` defeats the spec's own rule that a merge at an earlier step is escalated.** "System moves"
  says a merge while the issue is at `in_dev`, `integration`, ... skipped gates and the Chief of Staff must know. But
  any role may move its issue to `blocked` (M4: any role, `S` not in `{blocked, done, cancelled, backlog}`), and
  `blocked -> done` by `system` is trusted whatever the issue was doing before. A Developer at `in_dev` asks a question
  (legal `blocked`); if a linked pull request is merged while the issue waits, the issue closes with no note, which is
  exactly the gate-skip case the rule meant to catch. Expected: `blocked -> done` is `system` only when `blocked_from`
  (the `from` of the newest move into `blocked`, already in the facts) is `ready_for_human`; otherwise it is
  `illegal_move` and escalated as AC32b says. Same rule for the re-read of old "unknown actor" rows (AC32e). Add to
  AC32c/AC32d: `in_dev -> blocked` by an agent, then `system` `blocked -> done`: `illegal_move`, one note;
  `ready_for_human -> blocked` then `system` `blocked -> done`: `system`, no write.

## Non-blocking findings

- **N1. A pull request linked from the outside closes the issue with no note.** A role can put another issue's key in
  the title of a pull request the human is about to merge (or the key of its own issue in someone else's), so the
  merge closes an issue whose own work was never merged. With F1 fixed this only reaches issues at
  `ready_for_human`, whose work passed every gate, so the impact is a closed issue with an approved but unmerged pull
  request. Write it in the "System moves" residuals and in "Security" in those words (today the residual only names
  "code that merged a pull request on its own"). Optional hardening, if cheap: `system` only when the issue has no
  linked pull request that is open or closed without merge at check time.
- **N2. "Roles never merge" rests on role texts.** The spec names role texts and the human's approval. The actual
  control is the base branch rule (1 approving review, last-push approval) plus the guard refusing
  `--pr-auto-complete`. Say so, and say that a project without a required review loses this guarantee. No code change.
- **N3. Keeping `actor_type` without `actor_id` must not widen the agent or member case.** The adapter change keeps
  `actor_type` when `actor_id` is missing. An `agent` or `member` activity without `actor_id` must still be
  `illegal_move` ("unknown actor"), as AC25d says today. Add that case to AC32c's table test so the adapter change
  cannot turn it into a member move.

## Checked and fine

- F2 of the FOGO-177 security review: an illegal move into `done`, `cancelled`, `backlog` or `todo` gets the note and
  the Chief of Staff, no `fogon_resume_status` and no status write; once; the allow-list is unchanged (AC32b).
- The exception matches `system` exactly, needs `to: done`, and every other system move, actor type or missing type
  fails closed (AC32d). The contract marks the value and `actor_id` as `x-fogon-verify` for the Developer.
- Placement: the FOGO-177 description lists AC32b to AC32e; the size estimate is updated (about 380).
- Earlier items still open, not this revision's: N1 of the FOGO-187 security review (edit cut on the count) is in no
  issue; the Chief of Staff should place it in a follow-up before closing FOGO-172. F1, F3, F4, N2 and N3 of the
  FOGO-177 security review are code fixes; I check them at `security_review`, with N4 (AC34 mapping).

---

# FOGO-177 design review 2 (spec FOGO-172 revision 8)

Reviewed: branch `fogon/FOGO-177` at `8c5c31d` (`ae33b4d`, `8c5c31d`): "System moves", "Security", AC32c to AC32e,
"How the FOGO-177 design review was addressed".

Result: **approved** (0 blocking, 0 new non-blocking).

| Finding | Status | Where |
| --- | --- | --- |
| F1 | fixed | `blocked -> done` by `system` is `system` only when `blocked_from` at the activity's time is `ready_for_human`; an earlier step or unknown is `illegal_move`, escalated as AC32b. Same rule for the re-read of old rows. AC32c, AC32d (question then merge; unknown `blocked_from`), AC32e (seeded `blocked_from` `in_dev`). |
| N1 | fixed | The forged-title link residual is written in "System moves" and "Security", with the reason it is not hardened. |
| N2 | fixed | The real controls are named (base branch review and last-push approval, the guard refusing `--pr-auto-complete`); a project without a required review loses the guarantee. |
| N3 | fixed | Keeping `actor_type` without `actor_id` is for `system` only; `agent`/`member` without it stay `illegal_move` (AC32c). |

Abuse check of the new rule: to get `blocked_from` = `ready_for_human`, the issue must have been at `ready_for_human`,
which needs the CISO's approval or an illegal move (itself escalated). A role's legal `blocked` (M4) at an earlier
step now gives `illegal_move`. Nothing else in the spec changed.

Checked at `security_review`: F1, F3, F4, N2, N3 and N4 of the FOGO-177 security review in the code; AC32b to AC32e
with their tests; the `blocked_from` computed from the history cut at the activity's time (not the current status);
the `x-fogon-verify` result for the `system` value and `actor_id`. Still unplaced, for the Chief of Staff before
FOGO-172 closes: N1 of the FOGO-187 security review (edit cut on the count).
