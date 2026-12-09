# FOGO-191: the guard says when a role's message exists but its header is not readable

Status: design. Issue: FOGO-191. Builds on `.fogon/specs/FOGO-172.md` ("The guard's transition rule", M2 and M3).
No ADR (no hard-to-reverse decision, no new dependency). No contract: no HTTP endpoint changes.

## Problem

When `check_move` refuses a forward move (M2) or a send-back (M3) for lack of a message, it says
"<role> has not posted <a handoff | an approved verdict | a rejected verdict> for S -> T in this visit of S". It says
the same when the role did post a comment in this visit but `read_message_header` returned `Absent` (no fenced
```` ```yaml ```` block at the start, the usual mistake: `fogon: handoff` as plain text) or `Invalid` (a fenced block the
strict reader refuses). The agent then sees its comment on the issue and guesses at the wrong cause. FOGO-190
(2026-12-09) stayed in `todo` until a human explained it.

## Scope

- `Facts` (`crates/fogon-core/src/workflow/domain/transitions/facts.rs`) also records, for every agent comment of the
  thread whose header is not readable, its author id, its time and which of the two it was. `build` fills it;
  `build_before` gets it through `build` for the comments it keeps.
- `check_move` (`check.rs`) picks the refusal text for M2 and M3 from the newest own comment in the visit (below).
- Tests in `fogon-core` (`transitions/tests.rs`) and one end-to-end guard test in
  `crates/fogon-claude-code/tests/guard_workflow.rs`.

No code change is expected in `fogon-claude-code/src/guard/workflow.rs`: it already passes `Refusal.0` through. The
"post the verdict (or handoff) in its own command first" refusal for a command that posts and moves stays as it is.

## Non-goals

- No change to what counts. A comment without a valid fenced header still is no message, and the move is still
  refused. No change to `read_message_header`, to `Message`, to `newest_by`, or to which moves are allowed.
- No new reason for a valid header that is not a message for another cause (wrong `task:`, unknown `fogon:` kind):
  those keep "has not posted". Only `HeaderRead::Absent` and `HeaderRead::Invalid` get the new text.
- No change to the other refusals (M1, M5, M6, M7, D19 limit, "may not move").
- Routing in `fogond` (`routing.rs`) calls the same `check_move`; it only calls it after it read a valid message, so in
  practice it keeps today's text. No routing change is needed or tested beyond the existing tests passing.

## Behavior

### What `Facts` records

A new field `unreadable: Vec<Unreadable>` (oldest first), where `Unreadable { author_id: String, at: Timestamp,
header: HeaderFault }` and `HeaderFault` is `Missing` (from `HeaderRead::Absent`) or `Invalid` (from
`HeaderRead::Invalid`). Only comments with `author.kind == AuthorKind::Agent` are recorded (a member's comment is never
looked at, as for messages). It holds no text of the comment.

### Which text the refusal uses

Only in M2 (forward: handoff, or approved verdict on a gate) and M3 (send-back: rejected verdict), and only when the
move is already refused because `says(...)` is false:

1. Take the actor's agent id (`table.agent(actor)`); with none, today's text.
2. Among the actor's messages after `entered` (the visit, N1) and the actor's unreadable comments after `entered`,
   take the newest by `at`. The newest comment decides: it is what the role just did.
3. If it is an unreadable comment, the refusal is the matching line below; otherwise (a readable message that says
   something else, or nothing at all) it is today's "has not posted" text, unchanged.

A tie on `at` between a message and an unreadable comment by the same author cannot happen in practice; if it does,
the message wins (today's text).

### The lines

`<kind>` is `handoff` for a non-gate forward move and `verdict` for M2 on a gate and for M3. `<actor>` and `<S>` are
the policy's role and the current status, as in today's lines. Fixed text otherwise, one line, never comment text:

- Missing: `<actor>'s comment in this visit of <S> has no readable header: it must start with a ```yaml block holding
  fogon: <kind> (see ROLE.md)`
- Invalid: `<actor>'s comment in this visit of <S> has an invalid header: its ```yaml block is not closed or breaks
  the message format (see ROLE.md)`

(Each is a single line in the code; it is wrapped here only for width.)

## Security

- Input: comment bodies of the issue thread, untrusted. They are only passed to the existing `read_message_header`
  (bounded: 64 KiB, 1,000 lines). Nothing new is parsed, and no comment text reaches the refusal (AC8).
- Trust boundary: the author of a comment is the `author` Multica returns, compared to the table's agent id for the
  actor, exactly as messages are attributed today (FOGO-172; FOGO-96's limit applies the same way). Another agent or a
  member who posts an unfenced comment cannot change the text the actor sees (AC6). An actor whose own identity is
  spoofed only changes which of two refusal texts is shown: the decision is the same refusal either way.
- No secrets, no new I/O, no new reads: the thread is already read for the facts.

## Acceptance criteria

All automated, in `crates/fogon-core/src/workflow/domain/transitions/tests.rs` unless said otherwise. "Visit" means
after the issue's last entry into its status.

- AC1. No comment by the actor in the visit: M2 forward from a non-gate status is refused with exactly today's
  "<actor> has not posted a handoff for S -> T in this visit of S".
- AC2. The actor's only comment in the visit is `fogon: handoff ...` as plain text (no fence): the move is refused
  with the Missing line, naming `fogon: handoff`.
- AC3. The actor's only comment in the visit has a ```` ```yaml ```` fence that is not closed, and another one with a
  nested map: both refused with the Invalid line (not "has not posted", not Missing).
- AC4. The actor's only comment in the visit is a valid handoff for another transition: refused with today's "has not
  posted" text.
- AC5. On a gate status, an unfenced approved verdict (M2) and an unfenced rejected verdict (M3, below the D19 limit)
  are each refused with the Missing line naming `fogon: verdict`; a fenced invalid one with the Invalid line.
- AC6. Today's text is kept when the unreadable comment is not the actor's own in this visit: written by a member;
  written by another role's agent; written by the actor before the last entry into the status.
- AC7. The newest own comment decides: an unreadable comment followed by a valid handoff for another transition gives
  "has not posted"; a valid handoff for another transition followed by an unreadable comment gives the Missing line.
- AC8. With an unfenced comment whose body holds a newline and a sentinel string, the refusal contains no `\n` and not
  the sentinel.
- AC9. An allowed move still passes: a valid handoff for S -> T is allowed, also when an older unreadable own comment
  in the same visit comes before it; the existing tests in `tests.rs`, `move_check_tests.rs` and routing pass unchanged.
- AC10. End to end, in `crates/fogon-claude-code/tests/guard_workflow.rs`: the guard refuses
  `multica issue status FOGO-1 integration` for the developer whose only comment in `in_dev` is an unfenced handoff,
  and the reason contains "has no readable header".
- AC11. `make check` is green (CI).

## Size

About 60 lines of production code (`facts.rs` about 25, `check.rs` about 35), plus tests. One behavior, one pull
request; no sub-issues.

## New production dependencies

None.
