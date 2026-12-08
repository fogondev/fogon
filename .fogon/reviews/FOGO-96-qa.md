# FOGO-96 QA report (pass 3)

- Head: 470a06e (pull request #111; full sha from `git rev-parse origin/fogon/FOGO-96`) · Base: develop 5776c55dfa97ea6ea8e9173c6090c0a9118b8a6f
- Environment: macOS (Darwin 25.2.0), QA role user. The sandbox has no local port binding (D74), so `fogon qa run` cannot start the Multica emulator (pass 1, same failure on base and head). Decision A: live criteria are `PASS (CI)` only where a named CI test spawns the real fogond and the emulator.
- Budget: 0 exploratory scenarios (runner blocked); pass 3 read the diff since pass 2 (`91629fb..470a06e`, `crates/fogon-daemon/tests/api.rs` only, product code unchanged).

CI on 470a06e (run 48008276366; run 48008276373 for semgrep, trivy, gitleaks): test, coverage, lint, deny, architecture, semgrep, trivy pass. gitleaks fails on the known history finding cleared by PR #110 (human's decision, not counted). Before merge: #110 and #113 land and develop is merged into the branch with a normal push.

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 51 | PASS (CI) | core `card.rs` / `thread.rs` tests, fogon-yaml header tests; `test` run 48008276366 |
| 52 | PASS (CI) | `ac52_one_session_for_concurrent_calls_and_a_new_one_after_it_is_archived`, `ac52_an_unreachable_orchestrator_is_a_502_and_nothing_is_stored`, `ac52_a_project_without_a_chief_of_staff_cannot_open_a_chat`, `ac53_the_session_is_created_once_...` |
| 52b | PASS (CI) | `ac52_the_chat_is_refused_until_no_runtime_is_the_humans`, `ac52b_a_refused_chat_makes_no_chat_call_and_the_guard_fails_closed`, `ac52b_an_unknown_owner_and_an_unreachable_orchestrator_refuse_the_chat` |
| 53 | PASS (CI) | `ac53_a_long_thread_pages_each_message_once_and_cursors_belong_to_their_project`, `ac53_a_session_held_with_another_agent_has_no_chief_of_staff_author` (new: authors `human, other, human, other`), core `window.rs` |
| 53b | PASS (CI) | `ac53b_ac54_ac54b_ac55b_the_poller_follows_the_scripted_chief_of_staff`: fixture secrets and the `prompt` string absent from responses, frames, health, stdout and stderr |
| 53c | PASS (CI) | `untrusted.rs` tests |
| 53d | PASS (CI) | `ac53_the_session_is_created_once_...`, `ac53_a_long_thread_...` |
| 53e | PASS (CI) | `window.rs` tests |
| 54 | PASS (CI) | same poller test: baseline without events, `order_up` once with `pr_count: 0`, thinking then idle, reply, no repeated id; `turn` now asserts the reply shows within 4 s of finishing the turn |
| 54b | PASS (CI) | same poller test now changes the chips of the newest reply after the daemon read it, waits for `chat.quick_actions`, and asserts exactly one such event in the run, for that message id, with `[{"label": "Next<U+202E>one"}]` and no prompt; the 11 s settle after it covers later polls. Deviation noted: it edits the emulator state instead of using `quick_actions_after`, because that step applies at the daemon's own first read; the transition is the same |
| 55 | PASS (CI) | core thread tests and the poller test |
| 55b | PASS (CI) | `the_routes_of_part_ch1_are_the_contracts`; the poller test validates every `chat.*` frame and messages body and scans for tokens and secrets |

## Before and after
Not run (the emulator cannot start here). The pull request changes nothing under `qa/scenarios/**` or `qa/seeds/**` and no CLI command; fogond routes only.

## Reproduced bugs
Pass-1 F1/F2 and pass-2 F1/F2 are closed by the tests above.

## Exploratory
Not run (runner blocked). Not tried: wrong input on the new routes, Ctrl-C, second run.

## Repository hygiene
No generated or binary files added. None flagged.

## Findings
None blocking. Note for the human at The Pass: no live scenario ran in this environment; every behavior criterion rests on CI tests that spawn the real fogond and the emulator's scripted Chief of Staff, not on the real Multica (the real chat needs FOGO-109's setup).
