# FOGO-83 QA report

- Head: 2700572 (pull request #56) · Base: develop 99f5742
- Environment: macOS Darwin 25.2.0, agents' user
- Budget: 0 exploratory scenarios (see below)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 38 | PASS (CI) | `test`, `coverage` run 47892684337; test `the_turn_arguments_are_the_spec_ones_and_match_the_emulator_script`, `the_rendered_install_carries_the_roles_guard_policy`, config dir test |
| 39 | PASS (CI) | `test` run 47892684337; `each_watched_file_of_origin_marks_the_run_tampered`, `a_hook_symlink_is_tampering` |
| 41 | PASS (CI) | tests use the fake engine and emulator; Docker only behind `FOGON_TEST_DOCKER=1`; `test` run 47892684337 |
| 76 | PASS (CI) | `a_changed_or_deleted_install_marks_the_run_tampered`, `an_untouched_run_is_collected` (session file case at tests/container.rs:226) |
| 77 | PASS (CI) | `the_installed_policy_denies_claude_in_bash`; README documents what the cap does not see |

I read each test against its criterion. I did not run them locally: QA may not run cargo.

## Before and after
No scenario applies. The PR adds a library with no entry point (`fogon eval run` is E3b-3), so no command's behavior changed and `fogon qa run` has nothing to drive.
PR changes to `qa/scenarios/**` and `qa/seeds/**`: none.

## Reproduced bugs
None named.

## Exploratory
Not tried: nothing user-reachable exists yet. Re-test through the CLI in E3b-3.

## Repository hygiene
Files added: the integration report, provider.rs, container.rs, their tests, `claude-turn.json`. No generated or binary artifacts.

## Findings
None.
