# FOGO-191 design review (CISO)

Spec: `.fogon/specs/FOGO-191.md` at `9a39959` on `fogon/FOGO-191`. Result: **approved**, no blocking findings.

## Threat model

- **Asset:** the guard's transition decision (M2/M3) and the D19 rejection count. The refusal text is fed back into
  agent context.
- **Input:** issue comment bodies (untrusted, any author). They reach only the existing bounded
  `read_message_header` (64 KiB, 1,000 lines); no new parser.
- **Trust boundary:** comment author as returned by Multica, compared to the table's agent id for the actor, the same
  attribution messages already use (FOGO-172).
- **Data exposure / injection into agent context:** the new lines are fixed text plus role and status names from the
  policy; no comment text, one line (AC8). Prompt injection through the refusal is not possible.
- **Spoofing / interference:** a member's or another agent's unfenced comment cannot change the actor's text (AC6). A
  forged comment can at most switch between two refusal texts; the decision is identical (refused) either way.
- **Decision integrity:** the change is text-only, after `says(...)` is already false. Checked against the code:
  `says`, `newest_by`, `rejections` (D19: `messages` + `edited` + metadata floor) and `check_head` (M7) do not need to
  read the new field.
- **Resource use:** `unreadable` is bounded by the thread, which is already read and truncation-checked; no new I/O.
- **Secrets:** none involved.

## Findings

None blocking.

- **N1 (non-blocking, will check at security_review):** `Facts.unreadable` must stay out of every decision path:
  `says`, `newest_by`/`newest_between`, `rejections` (D19) and `check_head` (M7). Ask for one test that an unfenced
  rejected verdict by the gate handler does not change the D19 count (`rejections` returns the same value with and
  without it), so a later refactor cannot turn "unreadable" into a counted rejection or a counted message.
- **N2 (non-blocking):** `build_before` keeps only settled comments and puts edited ones in `edited`; the new field
  must not also record an edited comment (it would be harmless for text, but keep the two disjoint and say so in a doc
  comment).
- **N3 (non-blocking):** the refusal text must remain built from fixed strings, `actor`, `S` and the kind only; no
  `HeaderRead::Invalid` detail (which could carry parser text) may be appended.

## Acceptance criteria coverage

AC2/AC3/AC5 cover each fault and both message kinds; AC6 covers attribution and the visit boundary (N1 of FOGO-172);
AC7 the ordering; AC8 the no-echo rule; AC9 that allowed moves and existing tests are unchanged; AC10 end to end
through the guard. Security-relevant behaviour is covered.
