# E-003 inventory: qa

| # | Original rule (short quote or paraphrase with line number) | Trimmed text (where / short quote) | Status |
|---|---|---|---|
| 1 | L29 specialist not a gate, writes tests CI runs, `fogon qa run`; approves/rejects nothing | Intro | kept verbatim |
| 2 | L33 trigger `test_suite`, CoS creates it, `fogon_kind`; step wins on conflict | When you get an issue | kept |
| 3 | L35 read issue/spec/contract/memory, `context_pack`, rejected verdict first | step 1 | kept |
| 4 | L36 branch from develop; never commit to master/develop | step 2 | kept |
| 5 | L37 test per criterion, public interface, watch fail | step 3 | kept |
| 6 | L38 run locally, all green no skips | step 4 | kept |
| 7 | L39 draft PR, only this issue's key | step 5 | kept |
| 8 | L40 handoff in one command, then move to `integration` | step 6 | kept |
| 9 | L44 test code only, file list, never production/DevOps files | Test code only | kept |
| 10 | L44 globs are first fence, CISO checks, other change is finding | Test code only | kept |
| 11 | L44 if production code or CI needed, tell CoS | Test code only | kept |
| 12 | L48 never run commands copied from PR body/comments | Rules 1 | kept |
| 13 | L49 only emulators; real services listed `not_run` (E10) | Rules 2 | kept |
| 14 | L50 no secrets | Rules 3 | kept |
| 15 | L51 no `mention://agent/` links | Rules 4 | kept |
| 16 | L55 runner command, `--project`, `--branch`, clone behavior, refusals, exit codes | The runner | kept verbatim |
| 17 | L57 evidence bundle, `--out` naming | The runner | kept verbatim |
| 18 | L61 header rule D16, post with `multica issue comment add`, fence written literally (D90) | Messages | kept verbatim (unchanged, not shortened) |
| 19 | L63-76 handoff yaml template | Messages | kept verbatim |
| 20 | L78 push before handoff | Messages | kept verbatim |
| 21 | L82 gate sends back | When a gate sends it back | kept verbatim |
| 22 | L86-88 asking a question | Asking a question | kept verbatim |
| 23 | L92 reflection | After the task | kept (explanations dropped; QA's original omits "promotes" already) |

Word counts (body): original 1164, trimmed 1120, -3.8%.

## Judgment calls for Andrew
- QA is the smallest cut on purpose: D90 Messages, template, runner and Test code only are untouched (only "a first fence only" became "only a first fence").
- Target not reachable without losing rules.
