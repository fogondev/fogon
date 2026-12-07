# FOGO-83 QA report (second pass)

- Head: bbea5f6 (pull request #56; differs from 61b6c99 only in the integration report) · Base: develop 99f5742
- Environment: macOS Darwin 25.2.0, agents' user
- Budget: 0 exploratory scenarios (library with no entry point)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 38 | PASS (CI) | `test`/`coverage` green at 61b6c99 per the integration verdict; provider.rs tests on argv, config dir, installed policy |
| 39 | PASS (CI) | tests/container.rs tamper tests (config, hook, info/attributes, grafts, alternates, hook symlink) |
| 41 | PASS (CI) | fake engine and emulator only; Docker behind `FOGON_TEST_DOCKER=1` |
| 76 | PASS (CI) | changed/deleted install marks tampered; session file does not |
| 77 | PASS (CI) | `the_installed_policy_denies_claude_in_bash`; README states what the cap does not see |

Not run locally (QA may not run cargo). The 8 checks on the new head were still pending when I read them; they were green at 61b6c99 and the only later change is a docs file.

## Security fixes since the first pass
B-1: test `collect_never_loads_a_git_config_the_agent_wrote_in_the_run_root` exists (tests/container.rs:108). B-2: reuse filter requires `image.is_some()` (real.rs:351). Read, not executed.

## Before and after / Reproduced bugs / Exploratory
None applicable: no entry point until E3b-3. No changes to `qa/**`.

## Repository hygiene
Added files: provider.rs, container.rs, their tests, `claude-turn.json`, and review reports under `.fogon/reviews/`. No generated or binary artifacts.

## Findings
None.
