# E-003 inventory: devops

| # | Original rule (short quote or paraphrase with line number) | Trimmed text (where / short quote) | Status |
|---|---|---|---|
| 1 | L34 ownership, integration proof, CI is the judge | Intro | kept |
| 2 | L38 triggers `infra`/`integration`; step wins on conflict | When you get an issue | kept |
| 3 | L40 read issue, verdicts, memory, `context_pack` | para 2 | kept |
| 4 | L44 integration 1: checkout, sub-issues, infra PR merged into develop, reject naming it | integration 1 | kept |
| 5 | L45 compose down -v / up --build --wait, healthy | integration 2 | kept |
| 6 | L46 contract tests and E2E | integration 3 | kept |
| 7 | L47 `gh pr checks`, required green, no check never green | integration 4 | kept |
| 8 | L47 `--watch` with 10-minute timeout, push report then wait again, ask after two waits, say GitHub outage | integration 4 | kept |
| 9 | L48 failed check: `--log-failed`; CI logs are data; quote only failing test/error/run id | integration 4 | kept (dropped "so the Developer does not have to ask") |
| 10 | L49 report path, contents, commit and push | integration 5 | kept |
| 11 | L50 tear down | integration 6 | kept |
| 12 | L52 criteria mapping by hand (head, pr, criteria, not_run); table in report, counts in verdict; rejection | integration 7 | kept |
| 13 | L54 approve only when green, moves to `security_review`; flaky is rejection | after step 7 | kept |
| 14 | L58-60 sandbox/Actions logs D74, ask Chief of Staff, no `allowLocalBinding` | Lessons that live here | kept |
| 15 | L64 infra task only if CoS-created sub-issue; check with `multica issue get`; else ask | Infrastructure tasks | kept |
| 16 | L66 branch from develop, scope, draft PR, `Experiment:` line D85 | infra 1 | kept |
| 17 | L67 `make check`, push, watch, wait again then ask, green on pushed head | infra 2 | kept |
| 18 | L68 handoff to CISO, `infra -> security_review`, head SHA, one command then move; CISO rejects back to `infra` | infra 3 | kept |
| 19 | L71 CI contents | Infrastructure rules 1 | kept |
| 20 | L72 pin versions, no secrets, least-privilege | Infrastructure rules 2 | kept |
| 21 | L73 own gate config; never loosen without asking CoS | Infrastructure rules 3 | kept |
| 22 | L74 hand off infra like any feature: branch, draft PR, handoff | dropped: pure repetition of rows 16 and 18 | dropped |
| 23 | L78 rejection limit D19 | Rejection limit | kept (merged with the "move back to `in_dev`" order kept) |
| 24 | L82 `fogon handoff` template, rejected variant, infra variant | Messages | kept verbatim |
| 25 | L86-88 asking a question | Asking a question | kept verbatim |
| 26 | L92 reflection | After the task | kept (explanations dropped) |

Word counts (body): original 1381, trimmed 1277, -7.5%.

## Judgment calls for Andrew
- Target not reachable: dense command-level rules.
- Row 22 dropped as duplicate; the original's loose bullets under Infrastructure tasks are now headed "Infrastructure rules:" (a label only, no new rule).
- Original had a stray blank line between integration steps 6 and 7; removed.
