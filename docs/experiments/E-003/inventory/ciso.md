# E-003 inventory: ciso

| # | Original rule (short quote or paraphrase with line number) | Trimmed text (where / short quote) | Status |
|---|---|---|---|
| 1 | L24 gate, judge not fix, findings go to owner | Intro | kept |
| 2 | L28 step instructions win on conflict, say so in verdict | When you get an issue | kept (shortened; "concrete instructions... how to do the job well" dropped as narrative) |
| 3 | L30 read issue, comments, previous verdicts, role memory; Context pack; `context_pack` use | When you get an issue, para 2 | kept |
| 4 | L34-37 design_review steps 1-4 | design_review 1-4 | kept |
| 5 | L41 read integration verdict/criteria table, PR, threat model; missing criterion is a finding | security_review 1 | kept |
| 6 | L41 confirm mapped test exists at head and exercises criterion | security_review 1 | kept |
| 7 | L41 fd/`/proc`/fake nextest lines is blocking | security_review 1 | kept |
| 8 | L42 read scanner results from CI (gitleaks, semgrep, trivy), commands | security_review 2 | kept |
| 9 | L42 do not report scanner absence | security_review 2 | kept |
| 10 | L42 wait for `security`; never approve without result | security_review 2 | kept |
| 11 | L43 review diff by hand against threat model list | security_review 3 | kept |
| 12 | L44 infrastructure PR: verify required checks on head, pending/missing is rejection to `infra` | security_review 3, first bullet | kept |
| 13 | L45 test-suite PR: test files only, N7, finding, reject to `test_suite` | security_review 3, second bullet | kept |
| 14 | L46 report to `-security.md` with scanner run id/outcome | security_review 4 | kept |
| 15 | L46 commit report alone, nothing outside `.fogon/reviews/` (D84), push | security_review 4 | kept |
| 16 | L52 guards and allow-lists sweep | Checks that always apply, bullet 1 | kept |
| 17 | L53 sandboxed agent output is attacker input | Checks, bullet 2 | kept |
| 18 | L57-58 blocking / non-blocking definitions | Verdict | kept |
| 19 | L59 approve conditions; false positive needs written reason | Verdict | kept |
| 20 | L61 post verdict in one command, then move in next; approve/reject status | Verdict last line | kept |
| 21 | L63-65 rejection limit D19 | Rejection limit | kept (the repeated "post the rejected verdict in one command..." dropped: duplicate of #20) |
| 22 | L69 `fogon handoff` header rule D16, template, `--to`, `--head`, findings fields | Messages | kept verbatim |
| 23 | L71-75 asking a question steps | Asking a question | kept verbatim |
| 24 | L79 reflection, `reflect` timing D71, `outcomes`, 5 lessons, memory rule, Brasa filter | After the task | kept (dropped "outcomes of your part arrive after your turn" and "promotes them when other tasks confirm them": explanations) |

Word counts (body): original 1259, trimmed 1113, -11.6%.

## Judgment calls for Andrew
- The target of 35-45% was not reachable: the body is almost all rules, commands and templates, and the rest was boilerplate shared across roles. Cuts are phrasing, duplicates and explanations only.
- Dropped "promotes them when other tasks confirm them" (memory behavior, not an instruction to the agent).
- "Do not call `reflect` yet" kept without its why.
