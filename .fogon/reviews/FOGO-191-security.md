# FOGO-191 security review (CISO)

PR #163, head reviewed `35e95e923720467d9dd51f559cfd8850a0c30e6d`. Result: **approved**, no blocking findings.

## Scanners (CI, `security` workflow run 48310622610, on the head above)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148326487676 | pass |
| semgrep (`p/default`) | 148326487673 | pass |
| trivy | 148326487031 | pass |

All other required checks (architecture, coverage, deny, lint, test, gate) pass on the same head.

## Criteria table

AC1 to AC10 are mapped to tests that exist at the head and exercise their criterion (read in the diff:
`transitions/tests.rs` FOGO-191 block and `guard_workflow.rs::ac2_a_forward_move_needs_a_handoff_of_this_visit`).
AC11 (`make check`) is shown by the green required checks. No test writes to inherited or `/proc` descriptors or
prints fake nextest lines.

## Review against the design threat model

- **Decision unchanged:** the new text is chosen in `missing_message`, called only after `says(...)` is false in M2 and
  M3; the D19 limit and M7 still run after a valid message. `unreadable` is read only by `unreadable_newest`.
- **Design N1 (closed):** `rejections` reads `messages`, `edited` and metadata only; the test
  `an_unreadable_rejected_verdict_does_not_count_for_d19` compares the count with and without an unfenced comment by
  the gate handler, on top of a real rejected verdict.
- **Design N2 (closed):** `build_before` calls `build` on settled comments only, so `unreadable` and `edited` are
  disjoint; documented on the field.
- **Design N3 (closed):** both lines are fixed format strings over `actor`, the status and `handoff`/`verdict`; nothing
  from `HeaderRead` or the body is used. AC8 test checks no newline and no sentinel.
- **Attribution:** `unreadable_of` keeps agent comments only, matched on the table's agent id and `at > entered`, as
  messages are; ties go to the message (`m.at >= bad.at`). Member, other-agent and earlier-visit cases are tested.
- **Bounds:** the list is bounded by the thread, which is already truncation-checked; the header reader keeps its
  existing limits. No new I/O, dependency or secret.

## Findings

None blocking. Non-blocking: none new.
