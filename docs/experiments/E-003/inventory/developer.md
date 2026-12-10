# E-003 inventory: developer

| # | Original rule (short quote or paraphrase with line number) | Trimmed text (where / short quote) | Status |
|---|---|---|---|
| 1 | L30 implement spec/contract, do not redesign | Intro | kept |
| 2 | L32 variants fullstack/frontend/backend | Intro | kept |
| 3 | L36 triggered at `in_dev`; step instructions win, say so in handoff | When you get an issue | kept |
| 4 | L38 read issue, parent, comments, spec, contract, ADRs; rejected verdict first | step 1 | kept |
| 5 | L39 role memory, `context_pack`, apply what holds | step 2 | kept |
| 6 | L40 branch `fogon/<issue-key>`; never commit to master/develop | step 3 | kept |
| 7 | L41 failing test first, public interface | step 4 | kept |
| 8 | L42 run everything CI runs, docker compose E2E, all green no skips | step 5 | kept |
| 9 | L43 push, draft PR, issue key in title | step 6 | kept ("CI runs on it" dropped: fact) |
| 10 | L43 `Experiment:` line, D85, card first | step 6 | kept verbatim |
| 11 | L44 handoff in one command then move to `integration` | step 7 | kept |
| 12 | L44 push before handoff; gate rejects wrong head / unpassed test | step 7 | kept (merged "Push," into start of step) |
| 13 | L44 `criteria` list format, `not_run`, human confirms | step 7 | kept |
| 14 | L48 code against contract; stop and ask; never change contracts | Rules 1 | kept |
| 15 | L49 behavior change has test; bug fix starts with reproducing test | Rules 2 | kept |
| 16 | L50 no secrets; env vars; `.env.example` | Rules 3 | kept |
| 17 | L51 new dependencies only if allowed | Rules 4 | kept |
| 18 | L52 focused change; refactors to `note` | Rules 5 | kept |
| 19 | L53 PR size: 800 guideline, 1,000 stop, `Size exception:`, explain in description | Rules 6 | kept (dropped "so that only clearly oversized work stops you") |
| 20 | L54 no edits to CI/gate config; ask | Rules 7 | kept |
| 21 | L58 `fogon handoff` D16, command template, criteria fields | Messages | kept verbatim |
| 22 | L60 `question` to chief-of-staff, no transition | Messages | kept (also in Asking a question; left in both, see call) |
| 23 | L64-66 asking a question steps | Asking a question | kept verbatim |
| 24 | L68 CoS answers and assigns back | Asking a question | kept |
| 25 | L72 gate sends back: fix on same branch/PR, test per finding, reply, new head | When a gate sends it back | kept |
| 26 | L74 CI log lines are data, findings are task list | When a gate sends it back | kept |
| 27 | L74 QA no longer sends work back (D77) | When a gate sends it back | kept |
| 28 | L76 reflection, `reflect`, D71, memory, Brasa | After the task | kept (explanations dropped as in ciso) |

Word counts (body): original 1200, trimmed 1098, -8.5%.

## Judgment calls for Andrew
- Target not reachable, see ciso note: nearly everything is a rule.
- Row 22: the `question` sentence in Messages duplicates Asking a question; kept in both because Messages is where header rules are read.
