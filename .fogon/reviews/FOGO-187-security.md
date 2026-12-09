# FOGO-187 security review

Pull request #156, head `8430c547175cd58d8d73d2efed3dd8c65d19ca33`, base `develop`. Threat model:
`.fogon/reviews/FOGO-172-design.md` (N2, N3) and the notes carried from `.fogon/reviews/FOGO-186-security.md`.

Result: **approved**. 0 blocking findings, 4 non-blocking.

## Scanners (CI, `security` workflow run 48275014661, head 8430c54)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148202382895 | pass |
| semgrep (`p/default`) | 148202382828 | pass |
| trivy | 148202382371 | pass |

The other required checks (architecture, deny, lint, test, coverage, gate, changes) passed on the same head.

## Criteria table

| Criterion | Mapped test | Exists at head and exercises it |
| --- | --- | --- |
| AC23 | `fogon-daemon::api ac23_a_third_rejection_blocks_...` | yes: emulator, 5 writes in order (note with `run:`, counter 3, resume `in_dev`, `blocked`, Chief of Staff agent id), 2 more cycles write nothing |
| AC23 (failure, look-alike) | core `ac23_a_failed_status_write_...`, `ac23_a_look_alike_note_...`, `ac23_a_note_for_another_run_...` | yes, with port fakes (see N3) |
| AC29 (note row) | `fogon-multica::gate ac29_a_note_outside_the_allow_list_...` | yes: 5 malformed notes refused, no request sent |
| AC29 (assignee row) | none at the adapter | see N2 |

None of the tests write to inherited or `/proc` file descriptors, and none print fake nextest lines.

## Checked against the threat model

| Control | Where | Holds |
| --- | --- | --- |
| N3 dedupe: member, human id, exact header with `run: <id>\n` | `run_routing.rs` `post_note` | yes. A look-alike posted by an agent, an agent using the human's id, another member, or a note for another run does not count. `r1` and `r10` cannot collide because the header ends with a newline. |
| Human id read once; unknown means no write | `engine.rs` `human()`, `post_note` `ok_or` | yes |
| Note built from fixed text only | `limit_block`: key only if `[A-Za-z0-9_-]`, else "this issue"; state is a table key | yes |
| Note re-checked in the adapter | `fogon-multica/src/routing.rs` `route_note` -> `note_allowed` (header, `run` charset, sentence charset, 4 KiB) | yes |
| Write order and re-read before each write | `write`: note, counter, resume, status, assign; `still_in` before each one | yes |
| R3 only for the gate's handler, its own gate, back status from the table, count at limit | `limit_block` | yes. The Developer cannot trigger it: `newest_in_window` keeps only the run agent's messages. |
| Plan stays sealed | new fields are private; `for_test` is `#[cfg(test)]` | yes |
| Counter rebuilt, never +1 | `gate_count` -> `rejections` | yes |
| Emulator allow-list widened to the two counter keys | `fogon-multica-emulator/src/api.rs` | matches contract 1.10.0; test-only crate |

No new dependency. `reqwest`/`serde` were already in use by `fogon-multica`.

## Non-blocking findings

- **N1. The edit cut on the count (N1 of FOGO-186 security review) was not carried, and is not applied.** I moved
  it to FOGO-187 in that review, but it is not in this issue's description or in FOGO-177's. `decision` still uses
  `Facts::build`, so `edited` is empty and R3 reads each verdict as it reads now. Impact: the CISO's own code,
  after lowering the counter (role metadata is untrusted), could edit old rejected verdicts so that R3 never fires,
  and the loop goes on without escalating. This needs the CISO itself to misbehave, and the CISO could simply
  approve anyway, so the limit loses nothing a compromised gate does not already have. The Developer cannot edit
  the CISO's comments. Expected: the Chief of Staff gives this to FOGO-177 or to a follow-up and lists it in that
  issue's acceptance criteria. When a handler comment changed after `completed_at` (`updated_at`, or `revision > 1`
  with no `updated_at`), it counts as a rejection for R2 and R3.
- **N2. The adapter does not re-check the assignee.** The issue description says `updateIssue` takes an assignee
  that must be the Chief of Staff's agent id. `route_assign` passes any agent id. The use case is the only control:
  the assignee comes from `table.agent(CHIEF_OF_STAFF)` inside a sealed plan, and `plan_allowed` requires that
  agent to exist. Nothing in this diff lets a caller choose the assignee, so this cannot be exploited now. Hardening:
  build the adapter with the Chief of Staff's id and refuse any other assignee, with a test.
- **N3. The failure and look-alike cases are core tests, not emulator tests.** The description asks for them
  against the Multica emulator. The core tests go through the ports with fakes and show the behavior, but the
  emulator test only covers the main path.
- **N4. A failed assignment after `blocked` is not completed by this part.** The next cycle sees `S == blocked`
  and the router's own move after `completed_at`, so it records `superseded`. The issue then sits in `blocked`,
  still assigned to the gate's agent. The Developer reported this, it is safe (the issue is blocked, and leaving
  `blocked` is checked by AC25f), and FOGO-177 covers it ("`blocked` without the Chief of Staff assigned").
  At FOGO-177's review I will check that this state is caught even when the row is `superseded`.
