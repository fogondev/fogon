# FOGO-93 QA report

- Head: 55fefc1d204ee9ec2e64176dc606011f6efca607 (pull request #115) · Base: develop bcbfd85e9db79d5899a6bb75c8098f6bcba574fc
- Environment: macOS (Darwin 25.2.0), user fogon, runner `fogon qa run`
- Budget: 1 exploratory scenario, well under 45 min

## Acceptance criteria

The spec (`.fogon/specs/FOGO-93.md`, section Testing, "E2E: none in the app yet") says QA checks AC33/AC34 as `PASS (CI)` naming the tests. `fogond` has no runner scenario surface. CI on head 55fefc1: `ci` run 48096601022 (lint, test, coverage, deny, architecture all pass) and `security` run 48096601008 (gitleaks, semgrep, trivy all pass). All 8 checks of `gh pr checks 115` are green.

| AC | Result | Evidence |
| --- | --- | --- |
| AC33 (list, file order, tagline; 409 without factory) | PASS (CI) | `test`, run 48096601022: `ac33_the_brigade_lists_the_stations_in_file_order_with_the_roles_tagline`, `ac33_without_a_factory_the_brigade_asks_for_the_setup` |
| AC34a (permission rules and sources) | PASS (CI) | `test`: core `every_policy_entry_is_a_rule_in_order_and_stack_commands_say_so`, `without_a_stack_list_no_rule_comes_from_it` |
| AC34b (install_inputs) | PASS (CI) | `test`: core brigade.rs and load_tests.rs |
| AC34c (render equals install bytes) | PASS (CI) | `test`: `render_returns_exactly_the_bytes_install_writes_for_every_role` |
| AC34d (detail equals install output, no secrets) | PASS (CI) | `test`: `ac34d_the_station_detail_is_what_install_would_generate` |
| AC34e (memory read, escaped, cut, read-only) | PASS (CI) | `test`: `ac34e_the_memory_of_a_role_is_read_escaped_cut_and_never_changed`, brasa-sqlite `read_only.rs` |
| AC34f (missing/unreadable memory) | PASS (CI) | `test`: `ac34f_a_missing_or_unreadable_memory_is_reported_and_creates_nothing` |
| AC34g (404 / 409 refused) | PASS (CI) | `test`: `ac34g_an_unknown_agent_is_not_found_and_two_agents_of_one_role_are_refused` |
| AC34h (CLI stack_commands) | PASS + PASS (CI) | CI: `install_takes_stack_commands_from_the_factory_and_the_flag_wins`, `an_invalid_stack_command_in_the_factory_writes_nothing`. Live: `pass-1-perm/perm-bad-stack/head/01-...txt` (exit 1, one `error:` line, nothing installed) |
| AC34i (contract test; permissions check no drift) | PASS (CI) | `test`: `the_routes_of_part_c6_are_the_contracts` |

I did not rerun the CI test bodies locally: the runner is for binaries, and the spec assigns these to CI.

## Before and after
The PR changes `fogon permissions install`. The only committed scenarios (doctor, init, login) do not touch it. The PR changes nothing under `qa/scenarios/**` or `qa/seeds/**`. No regression scenario covers `permissions`, so there is no before/after pair. My one scenario was head only, because the runner could not read it from the base checkout.

## Reproduced bugs
None named in the issue.

## Exploratory
1. `fogon permissions install` with `stack_commands: [sudo]` in factory.yaml: exit 1, `error: work/factory.yaml: stack_commands[0]: "sudo" may never be granted to a role`, nothing written. PASS.

Not tried: ctrl-C, a second `permissions install` run, and file permissions on the written files. `fogond` itself has no runner scenario surface.

## Repository hygiene
Added files: specs, review reports, `brigade.rs` (core and daemon) and `read_only.rs`. No generated or binary artifacts.

## Findings
None.
