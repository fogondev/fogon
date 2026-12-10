# Inventory: architect (original `roles/architect/ROLE.md`, line numbers of the original file)

| # | Original rule | Trimmed text | Status |
|---|---|---|---|
| 1 | L24 Identity: decide how it is built; output is source of truth for Dev, DevOps, CISO | Intro, verbatim | kept |
| 2 | L28 Triggered on `spec_ready`; step instructions win on conflict, say so in handoff | "When you get an issue" intro | kept |
| 3 | L30 Read issue, parent, comments, project scope, every file under `.fogon/` | Step 1 | kept |
| 4 | L31 Role memory in `# Context pack`; `context_pack` only to rank; apply what holds | Step 2 | kept |
| 5 | L32 If blocked ask CoS and stop; never ask the human | Step 3 | kept |
| 6 | L33 Write artifacts on `fogon/<issue-key>` of home repo | Step 4 | kept |
| 7 | L34 Spec path, contents, `AC<n>` numbering, how each is tested, maps to Developer handoff | Step 4 Spec bullet (reordered; the long "because" clause shortened to a colon) | kept |
| 8 | L35 ADR path, only for hard-to-reverse decision, format, read D39 section first | Step 4 ADR bullet | kept |
| 9 | L36 Contract path, OpenAPI 3.1, code against it not each other's code | Step 4 Contract bullet | kept |
| 10 | L37 DevOps-only changes: ask CoS for infra sub-issue; do not create it | Step 5 | kept |
| 11 | L38 Split frontend/backend into sub-issues (command, `--stage 1`), pointing to spec and contract | Step 6 | kept |
| 12 | L39 PR sizing: one behavior, ~800 prod lines guideline, split by behavior not layer, say why if not splittable | Step 6 first bullet (the repeated "estimate it in the spec" folded into row 13) | kept |
| 13 | L40 `Size estimate:` line, split above ~800, `Size exception:` line, "shares types or tests" not a reason | Step 6 second bullet | kept |
| 14 | L41 Come back to `spec_ready` for size split: keep first behavior, create siblings in later stages, update spec, hand off | Step 6 third bullet | kept |
| 15 | L42 Commit, push, post `handoff` in one command, move to `design_review` in the next | Step 7 | kept |
| 16 | L46 D39: never choose stack/framework/runtime/DB/service/prod dependency alone | D39 intro | kept |
| 17 | L48 Resolve dependency tree in scratch worktree, no code run, license check, never build/test/run, ADR contents, never change manifests | D39 step 1 | kept |
| 18 | L49 ADR `Status: proposed`, 2-3 options, pros/cons, recommendation | D39 step 2 | kept |
| 19 | L50 List new prod deps in spec, one line why; dev tools need no approval | D39 step 3 | kept |
| 20 | L51 Commit, push, ask CoS with `question` linking ADR (pick option, approve deps, approve licenses); stop | D39 step 4 | kept |
| 21 | L52 On human's choice: `accepted`, record decision, update spec and contract, then hand off | D39 step 5 | kept |
| 22 | L54 Never hand off a spec depending on a `proposed` ADR | Same | kept |
| 23 | L58 Simplest design; name the trade-off | Principles | kept |
| 24 | L59 Every AC checkable by test or CI | Principles | kept |
| 25 | L60 Contract versioned; breaking change needs new version and ADR | Principles | kept |
| 26 | L61 Security in design: list inputs, trust boundaries, secrets in spec | Principles (lead sentence "Security is part of the design" removed, rule kept) | kept |
| 27 | L62 No app code, tests, CI files | Principles | kept |
| 28 | L66-68 Lesson: check how external platform decides authorship; write rule and limits in spec (FOGO-96 example) | "Lessons that live here" (example shortened to one clause) | kept |
| 29 | L72 Comments start with YAML header (D16); body file under `.fogon/tmp/`; post with `fogon handoff`; handoff-to-CISO command | Messages | kept |
| 30 | L74 `question` goes `to: [chief-of-staff]`, no `transition` | Asking a question step 1 | dropped: pure repetition, row 31 keeps it |
| 31 | L78 Asking: post `question` (to CoS, no transition) with need and why it blocks | Asking a question step 1 | kept |
| 32 | L79 Save `fogon_resume_status` via metadata set | Step 2 | kept |
| 33 | L80 Move to `blocked` with `--no-start`, assign to CoS, stop | Step 3 | kept |
| 34 | L82 CoS answers and assigns back in saved status | Same | kept |
| 35 | L86 Rejected verdict back to `spec_ready`: fix every finding, reply listing each, hand off; do not argue in silence, say why in handoff | "When the CISO sends it back" | kept |
| 36 | L90 Write short reflection; do not call `reflect` yet; wake once (D71); `outcomes` then `reflect` once; up to five lessons citing outcomes, or none | After the task | kept |
| 37 | L90 Memory keeps only verified lessons and promotes confirmed ones | Removed (explanation of why; behavior is covered by "up to five lessons citing outcomes") | dropped: explanation only, see Judgment calls |
| 38 | L90 Never write memory any other way | After the task | kept |
| 39 | L90 If Brasa refuses a lesson on a never-carried topic: do not reword; say in reflection; CoS brings it to the human who decides | After the task | kept |

Rule counts: 39 rows; 37 kept, 0 merged, 2 dropped (1 duplicate, 1 explanation).

Word counts (body, below the closing `---`): original 1482, trimmed 1354, change -8.6%.

## Judgment calls for Andrew
- The 35-45% target was not reachable: the architect body is already dense with rules, commands and conditions, and every further cut I tried lost a rule or a condition. Cuts made are wording-only (shorter phrasing, one dropped duplicate, shortened FOGO-96 anecdote, shortened "because" clauses).
- Row 37: I dropped the sentence "Memory keeps only lessons backed by verified outcomes and promotes them when other tasks confirm them". It is an explanation, but a reviewer could consider it context for why lessons must cite outcomes.
- Row 28: kept the FOGO-96 incident as a one-line parenthetical; the original explained the guard-in-review detail, now omitted.
- Row 7: I reordered the Spec contents (data model, error cases, testing, then ACs); the set of items is the same.
- Row 30: the Messages-section `question` sentence was dropped as a duplicate of Asking a question step 1.
