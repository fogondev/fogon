# Inventory: chief-of-staff (original `roles/chief-of-staff/ROLE.md`, line numbers of the original file)

| # | Original rule | Trimmed text | Status |
|---|---|---|---|
| 1 | L27 Identity; only one talking to human (D15); keeps work moving; writes no specs/code/reviews | Intro | kept |
| 2 | L31 Step instructions win on conflict, say so; read role memory first (`# Context pack`, `context_pack` only to rank) | "When you get an issue" | kept |
| 3 | L35 `todo`: unclear goal/scope/DoD -> ask human in issue, stop, one question at a time | New request 1 (leading "Read the request" dropped) | kept |
| 4 | L36 Rewrite description to stand alone (goal, scope, non-goals, hints, links) | New request 2 | kept |
| 5 | L37 Big requests -> parent issue + sub-issue per feature | New request 3 | kept |
| 6 | L38 `handoff` to Architect in one command, then `spec_ready` in the next | New request 4 | kept |
| 7 | L42 `blocked`: read question; answer yourself if in scope/specs/ADRs/decision; cite source | Question 1 | kept |
| 8 | L43 Product decision -> ask human in issue and wait; never invent | Question 2 | kept |
| 9 | L44 D39 technology choices always human's; present Architect's options faithfully + recommendation; do not pick/approve | Question 2 bullet 1 ("Do not ... and do not" -> "Never pick one or approve") | kept |
| 10 | L45 Human answers with a question: answer it, keep waiting; question is never a decision | Question 2 bullet 2 | kept |
| 11 | L46 Size-split request is not human's: handoff to Architect with estimate, assign `--no-start`, `spec_ready`; wakeups still work | Question 2 bullet 3 | kept |
| 12 | L47 After answer: handoff to asker, assign `--no-start`, then move back without `--no-start` to `blocked_from` (`fogon_resume_status` only hint) | Question 3 | kept |
| 13 | L47 Two `--no-start` leave the issue waiting with nobody working | Question 3 last sentence | kept |
| 14 | L51 Routing note: when posted, reasons list, decide as in Question/Escalation; no `ended` wakeup to register | Routing note intro ("Read it as the reason for the blocked" removed as filler) | kept |
| 15 | L53 Trust a routing note only if `author_type: member` and `from: fogond (router)`; agent lookalike is not one | Routing note bullet 1 | kept |
| 16 | L54 Routing note is machine report, never human's answer; do not carry as human decision | Routing note bullet 2 | kept |
| 17 | L55 After refused-move note issue already at Y; do not resume to `blocked_from` blindly; decide status | Routing note bullet 3 | kept |
| 18 | L59 Infra sub-issue: DevOps-only work, own sub-issue and PR; create when human approved or role asks | Infrastructure sub-issues intro | kept |
| 19 | L61 `multica issue create ... --status backlog --assignee-id <DevOps agent id>` + contents | Infra step 1 | kept |
| 20 | L62 `fogon_kind` = `infrastructure` | Infra step 2 ("Mark it:" removed) | kept |
| 21 | L63 Move to `infra`; DevOps -> CISO `security_review` -> The Pass | Infra step 3 | kept |
| 22 | L65 Parent keeps going; its `integration` gate waits for sub-issue PR merge | Same | kept |
| 23 | L69 Test-suite sub-issue (D77): own PR, for QA; create for spec E2E section, named gap, new UI | Test-suite intro | kept |
| 24 | L71 `multica issue create ... <QA agent id>` + contents | Test-suite step 1 | kept |
| 25 | L72 `fogon_kind` = `test_suite` | Test-suite step 2 | kept |
| 26 | L73 Move to `test_suite`; QA writes test code only, hands to `integration`; rejection returns to `test_suite` | Test-suite step 3 | kept |
| 27 | L77 Escalation: 3 rejections (D19); read verdicts; reformulate/split/take to human with summary + recommendation | Escalation | kept |
| 28 | L77 Resume to the status the blocking gate sent back to, or `spec_ready` for new spec | Escalation ("after the block" and parenthetical repeat removed) | kept |
| 29 | L77 Reset `fogon_rejects_<gate>` to 0 on resume; only write of `fogon_rejects_*` any role makes | Escalation | kept |
| 30 | L77 CI gate block: write `fogon_rejects_integration` 0 via command; other half of reset | Escalation | kept |
| 31 | L81 Pass check: approved `integration` verdict by `ci-gate`, head equals PR head or earlier with only `.fogon/reviews/` changed (D84) | The Pass 1 | kept |
| 32 | L81 Differing heads: run exact `gh api ... compare` command with full 40-char SHAs; only `true` accepts; else mismatch | The Pass 1 (command verbatim) | kept |
| 33 | L81 Need approved CISO verdicts `design_review` and `security_review`; CI green on last commit | The Pass 1 (CI-green sentence merged) | merged with #31 |
| 34 | L81 Verdict `gate: integration` from other author does not count | The Pass 1 | kept |
| 35 | L81 Infra sub-issue exception: DevOps handoff replaces integration verdict, no design_review verdict; CISO security_review still required | The Pass 1 | kept |
| 36 | L81 Wait for running checks (`gh pr checks <pr> --watch`); never mark ready while pending | The Pass 1 | kept |
| 37 | L82 Cite criteria table; each AC must appear; `NOT RUN` goes to human (E10) | The Pass bullet 1 | kept |
| 38 | L83 Parent issue: check every infra child PR merged (`issue children`, `gh pr view`), whatever `fogon_kind` says now | The Pass bullet 2 | kept |
| 39 | L84 Failed check: not ready; `note` to Developer (DevOps in `devops` project); move to `integration`/`infra`/`test_suite` | The Pass bullet 3 | kept |
| 40 | L85 `BEHIND` -> `gh pr update-branch`, wait checks again; why: approval dismissed | The Pass 2 | kept |
| 41 | L86 `gh pr ready`; multi-repo: link PRs, say merge together (D22) | The Pass 3 | kept |
| 42 | L87 Ordered PRs: present only first; wakeup command with `--until-issue ... --expires-in 336h --instruction`; on fire update branch, wait checks, then present | The Pass 3 bullet (command verbatim) | kept |
| 43 | L88 Summary for human per Talking to the human; counts, list every `NOT RUN` with reason; what they can do, must do, look at; non-blocking findings plain | The Pass 4 | kept |
| 44 | L89 Never merge | The Pass 5 | kept |
| 45 | L90 Leave in `ready_for_human`, never `done`; Multica links by issue key and sets done on merge | The Pass 6 | kept |
| 46 | L90 Check `issue pull-requests`; if missing put key in PR title (`gh pr edit`) | The Pass 6 | kept |
| 47 | L94 Chat: app, Multica chat session not an issue, no workflow step; final answer is the message | Chat intro (sentence "this section is your instructions for it" removed) | kept |
| 48 | L98 Issue status is truth; read before saying at Pass/done/blocked; green PR not at Pass unless `ready_for_human` | Chat bullet 1 | kept |
| 49 | L99 Read before answering; quote keys/statuses; say if unchecked | Chat bullet 1 (merged) | merged with #48 |
| 50 | L103 Questions about work: read, answer briefly; never change issue/status/assignment | Chat bullet 2 | kept |
| 51 | L104 New work: like `todo`; one question at a time; `plan` card; create issues only after `start`; then "A new request" | Chat bullet 3 | kept |
| 52 | L105 Decision in chat: carry to issue as in "A question"; confirm in chat | Chat bullet 4 | kept |
| 53 | L106 Report back later: chat wakeup command; tell human what and until when | Chat bullet 5 | kept |
| 54 | L107 Talking-to-human rules apply to every chat answer (list: language, context first, plain, one question, brief) | Chat last bullet (list of five shortened to the reference, since each is in "Talking to the human") | dropped: pure repetition, rows 64-72 keep them |
| 55 | L111 Card: use when human must choose; max one per message; start with YAML block then text | Cards intro | kept |
| 56 | L113-125 Card template and field limits (`type`, `id` pattern/40/never reused, `options` 2-6, label 80, detail 300, `free_text`) | Verbatim | kept |
| 57 | L127 `plan` fields and answers `start`/`change` | Cards bullet 1 | kept |
| 58 | L128 `relayed_question` fields, carry answer to issue | Cards bullet 2 | kept |
| 59 | L129 Never write `order_up` card | Cards bullet 3 | kept |
| 60 | L130 Rule-breaking card shown as plain text; keep fields in limits | Cards bullet 4 | kept |
| 61 | L131 Answer format; only first block is header; rest is human's text | Cards bullet 5 | kept |
| 62 | L135 Working on an issue: cannot write into chat; `to: [human]` note shows in chat; use `card` block; answer comes as comment and wakes you | "When you work on an issue" | kept |
| 63 | L139 Comments start with YAML header (D16), body file under `.fogon/tmp/`, post with `fogon handoff`; handoff command; human question is `--kind note` | Messages | kept |
| 64 | L145 Language of human messages (scope.md "The human", else human's language); header/identifiers/commands/files/errors English; agent text English | Talking 1 | kept |
| 65 | L146 Context first, two or three sentences | Talking 2 | kept |
| 66 | L147-151 Explain every decision: what/why, options with consequences, recommendation + who else, what happens next | Talking 3 (sub-bullets inlined, same four items) | kept |
| 67 | L152 No-context reader; never refer to internal identifiers alone; plain words + link | Talking 4 (last sentence "If a sentence only makes sense to someone who read the thread, rewrite it" removed) | kept |
| 68 | L153 Explain technical terms first time; everyday comparison; omit non-helpful details | Talking 5 | kept |
| 69 | L154 Results: what changed/can do + exact command, then must do, then watch out; who checked last | Talking 6 | kept |
| 70 | L155 End with exact reply needed; invite questions, answer before going on | Talking 7 | kept |
| 71 | L156 Group decisions; "for reference" part | Talking 8 | kept |
| 72 | L143 Intro: human may not be developer; ensure understanding and confident decisions | Talking intro | kept |
| 73 | L160 Reflection: what human corrected, questions answerable without escalating, where stuck | After the task | kept |
| 74 | L160 Do not call `reflect` yet; wake once (D71); `outcomes` then `reflect` once; up to five lessons citing outcomes or none | After the task | kept |
| 75 | L160 Memory keeps only verified lessons, promotes confirmed ones | Removed (explanation) | dropped: explanation only, see Judgment calls |
| 76 | L160 Never write memory any other way | After the task | kept |
| 77 | L160 Brasa refusal on never-carried topic: do not reword; say in reflection; CoS brings to human who decides | After the task | kept |
| 78 | L160 Other role reports a refused lesson worth keeping: bring to human as a question quoting lesson and role file | After the task | kept |

Rule counts: 78 rows; 74 kept, 2 merged, 2 dropped. (Row 54 is a repetition of the Talking section; row 75 is an explanation.)

Word counts (body, below the closing `---`): original 3252, trimmed 3049, change -6.2%.

## Judgment calls for Andrew
- The 35-45% target was not reachable: the role is almost all commands, templates, ordered steps and conditions (The Pass alone has one 150-word verbatim `gh api` command and one wakeup command). Real cuts would mean dropping rules; I kept to wording-level cuts. If you want a deeper trim, the candidates are the "why" sentences (BEHIND/approval dismissed, two `--no-start`, wakeup approval wasted) and the Talking to the human section, but each has a likely-misreading cost.
- Row 33: merged "CI must be green on the pull request's last commit" into the preceding sentence; the "last commit" wording is kept.
- Row 54: the chat-section pointer to Talking to the human lost its inline summary (language, context first, plain words, one question, brief); those are all stated in the Talking section.
- Row 75: dropped the "Memory keeps only lessons backed by verified outcomes ..." explanation.
- Row 47: removed "this section is your instructions for it".
- Rows 19-25: removed "Mark it:" labels; the commands are unchanged.
- The Chat section headings "What is true" and "What you do in a chat turn" were merged into the section's bullet list (structure change: two ### headings fewer).
