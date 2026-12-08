# FOGO-95 QA report

- Head: e6556dcf1662b7d48b79a9c69937dc9ca49b6844 (pull request #116) · Base: develop bcbfd85e9db79d5899a6bb75c8098f6bcba574fc
- Environment: macOS Darwin 25.2.0, agents' user, runner `fogon qa run`
- Budget: 0 exploratory scenarios (the QA sandbox cannot start the emulators, see Limitation)

## Limitation
No live run: `fogon qa run` cannot start the Multica emulator in the QA sandbox. `doctor.yaml` and `init-ssh-origin.yaml` fail identically on base and head (`pass-1-regression.evidence.md`), so not a regression. Per the Chief of Staff's answer (standing human rule), server criteria QA cannot run live are `PASS (CI)`, naming the tests. For The Pass: C8's routes were not exercised live.

## Acceptance criteria
CI on head: test run 48094438680 (pass, 3m25s), coverage (pass, 4m9s), lint, architecture, deny, gitleaks, semgrep, trivy all pass. I checked in the test code that each criterion has a test exercising it.

| AC | Result | Evidence |
| --- | --- | --- |
| 39 | PASS (CI) | `ac39_the_setup_check_reads_the_machine_and_never_a_token` (daemon api.rs) |
| 39a | PASS (CI) | `the_exit_code_is_the_answer_and_the_call_is_exact`, `a_slow_gh_is_killed_with_its_whole_group`, `a_gh_only_in_a_relative_entry_is_not_found_and_gemini_follows_the_path` (host-runtime gh_status.rs) |
| 39b | PASS (CI) | `ac39b_the_doctor_reports_what_the_orchestrator_says` |
| 39c | PASS (CI) | `runs_are_one_at_a_time` (setup.rs unit; serializes fake work futures, not a fake Orchestrator) |
| 39d | PASS (CI) | `ac39d_the_orchestrator_read_says_if_a_token_is_stored_never_which` |
| 39e | PASS (CI) | `names_details_and_notes_are_escaped_and_cut` |
| 40, 40c | PASS (CI) | `ac40_ac40c_the_inspect_reads_a_folder_and_never_a_credential` (origin `https://user:tok@github.com/...?a=b#c` returned without userinfo/query/fragment; secret absent from all replies and output) |
| 40a | PASS (CI) | `ac40a_the_inspect_refuses_what_is_not_a_canonical_folder_in_the_home`, `without_a_canonical_home_nothing_is_inspected` |
| 40b | PASS (CI) | `ac40b_only_the_git_config_is_read`, `the_config_reader_checks_the_descriptor_and_the_size` |
| 40d | PASS (CI) | core: `reads_the_origin_url_in_its_forms`, `strips_credentials_from_remote_urls`, `refuses_remote_urls_that_could_mislead`, `a_credential_never_survives_whatever_its_shape`, `the_https_dot_git_and_ssh_forms_are_the_same_repository` |
| 40e | PASS (CI) | `the_routes_of_part_c8_are_the_contracts` |

## Before and after
`doctor.yaml`, `init-ssh-origin.yaml`: same failure on base and head (emulator/git setup in the sandbox). No difference. The only intended behavior change is `redact_userinfo` (`https://host/a?x=SECRET@y` now `https://***@y`), stated in the PR as AC40d.

## Reproduced bugs
None named.

## Exploratory
Not run (budget unused; no emulator). Not tried: broken config, Ctrl-C, second run, permissions.

## Repository hygiene
Added files: specs, contract, reviews, Rust sources and tests only. No generated or binary artifacts. No changes to `qa/scenarios/**` or `qa/seeds/**`. New dependency: workspace crate `fogon-host-runtime` in `fogon-daemon`.

## Findings
None.
