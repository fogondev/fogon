# FOGO-147 security review (CISO)

Pull request 130, head `8015716` (`8efca1f` plus the integration report, docs only), base `develop`.
Threat model: `.fogon/reviews/FOGO-143-design.md`. Result: **approved**, no blocking findings.

## Inputs

- QA: no QA verdict and no QA report. The human decided `skip-qa` for this issue (card `q-fogo147-qa-env`): the
  host suite passed 1925 of 1925 on `8efca1f` merged with `develop`, and this pull request removes the `qa` gate
  itself (D77). Nothing to import.
- Integration: DevOps approved on `8efca1f` (`.fogon/reviews/FOGO-147-integration.md`). This issue still runs the
  old flow, so there is no `ci-gate` criteria table; I mapped the criteria to tests by hand (below).

## Scanners (CI, `security` workflow, run 48145436571, head `8015716`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147758023829 | pass |
| semgrep (`p/default`) | 147758023299 | pass |
| trivy | 147758023863 | pass |

The `ci` workflow (run 48145436433) was still running `test` and `coverage` on `8015716` at review time; it was
fully green on `8efca1f`, and `8015716` only adds the integration report. The Pass waits for it.

## Carried design findings

| Finding | Where | Status |
| --- | --- | --- |
| F2 CISO duty | `roles/ciso/ROLE.md` step 1 | Done: criteria table, each mapped test exists and covers its criterion, `/proc` and inherited fd writes and nextest-shaped prints are blocking. Pack test asserts it. |
| F3 reset | `roles/chief-of-staff/ROLE.md`, escalation | Done: the Chief of Staff writes 0 to `fogon_rejects_integration` on resume. Pack test asserts it. |
| N1 base pinned | `load.rs` `base_branch`, `install/mod.rs` `check_ci_gate`, `render.rs` `ci_gate_command` | Done: default `develop`, `valid_branch` at load and again at install, `plain_word` so the hook command line carries it unquoted safely; written as `--project <id>=<url>@<base>`. |
| N3 no tools, no MCP | `render.rs` `CI_GATE_DENY`, `layout_with` | Done for settings and `mcp.json`; see notes 1 and 2. AC33's fallback check stays with the human's rollout. |
| N4 The Pass | `roles/chief-of-staff/ROLE.md`, The Pass 1 | Done: every infrastructure child's PR merged, whatever `fogon_kind` says now. |
| N5 warm pool | `docs/DESIGN.md` D76 | Done: the `ci-gate` token is under D66 R1. A pack test asserts it. |

## Hand review

- Hook command line (runs outside the sandbox): every value is checked before it is written (`plain_path` for `gh`,
  `plain_word` for the ids and the base, `plain_repo_url`, `valid_branch` rejects a leading `-`). No quoting gap found.
- `gh` is resolved once at install from the installing user's `PATH`, absolute and canonicalized; relative `PATH`
  entries are skipped.
- `ci-gate` policy: no read, write, command or multica grant; the guard refuses every command and write (tests
  `guard_ci_gate.rs`). The guard blocks any tool not on its list, so tools missing from `CI_GATE_DENY` are still
  refused, except the guard's free tools (note 1).
- Workflow template: the two `integration` variants are selected by `when`; a duplicate status key without distinct
  `when` is refused. Test-suite rejections return to `test_suite` in the gate code (A1).
- Sync blocker for issues still in `qa`: present (AC41), see note 4.
- No new dependency (`Cargo.toml` unchanged), no secret, no new network surface.
- F2 at this head: no code in the diff writes to `/proc` or inherited fds or prints nextest-shaped lines. The one new
  `println!` is a skip message in `fogon-cli/tests/permissions.rs` (note 5).

## Criteria mapping (by hand)

| AC | Test(s) at the head |
| --- | --- |
| AC28 | `load_tests`: `the_integration_gate_is_checked_against_the_team`, `a_ci_gate_agent_must_use_claude_code` |
| AC29 | `fogon-yaml` pack: `a_when_is_checked_and_a_status_repeats_only_for_distinct_gates`, `a_status_key_repeats_only_for_steps_with_different_gates`; `a_devops_project_renders_the_devops_gate` |
| AC30 | `fogon-claude-code` install: `ci_gate_settings_have_the_one_hook_and_deny_every_tool`, `ci_gate_gets_no_mcp_json_and_no_memory_hooks`, `ci_gate_without_inputs_has_no_user_prompt_hook`, `ci_gate_inputs_are_recorded_for_check_and_refused_when_unsafe`; `guard_ci_gate.rs`; `fogon-cli` `a_ci_project_needs_gh_and_a_synced_state_to_install` |
| AC31 | pack: `the_handoff_transitions_skip_qa`, `nothing_says_qa_is_a_status_or_approves`, `the_ci_gate_role_has_no_permissions_and_a_fixed_reply`, `the_design_says_the_ci_gate_token_follows_rule_r1_of_d66` |
| AC32 | docs check in CI, `the_design_says_...` |
| AC41 | `plan_tests` `ac41_an_issue_still_in_qa_is_a_blocker_and_nothing_is_written`; pack `test_suite_is_handled_by_qa_automation_and_goes_to_integration` |
| AC42 | `the_base_branch_defaults_and_is_validated`; install test asserts `--project ...@develop` and `@release/1.x` |
| AC33 | manual, the human's rollout (not run) |

## Non-blocking findings

1. **`CI_GATE_DENY` is not "every built-in tool".** It lists 15 names; `ExitPlanMode`, `ToolSearch`, `BashOutput`,
   `KillShell` and newer tools (`Monitor`, `CronCreate`, `ScheduleWakeup`, `Workflow`, `SendMessage`,
   `RemoteTrigger`, `EnterWorktree`, ...) are missing. Today the guard's PreToolUse hook (matcher `*`) refuses every
   unknown tool, and the free tools it lets through touch neither files nor network, so nothing is exploitable. But
   the spec's "even if a hook is missing" rests on settings alone, and new Claude Code tools appear often. Fix later:
   start the agent with an explicit empty tool set if the provider allows it, or add a test that compares the list
   with the provider's current tool list.
2. **The empty `mcp_config` holds by contract, not by a test.** Sync never sends `mcp_config` (contract and
   `fogon-multica/tests/sync.rs`), so a new agent has none, but nothing stops the human from loading one during the
   rollout (D54 does that for the other roles), and the guard lets every `mcp__*` call through. The settings deny
   `mcp__*` is the only control there. At the rollout: do not load an `mcp.json` into the `ci-gate` agent.
3. **`gh` is pinned to its canonical path.** On Homebrew that is the versioned Cellar path; `brew upgrade gh`
   removes it and the gate fails (closed) until `fogon permissions install` runs again. An availability point, not
   a security one; worth a line in the rollout notes.
4. **The `qa` blocker ignores skipped records.** `issues_in_retired` uses only `Collected.items`; an issue whose row
   is skipped as malformed is not reported, so it could be stranded in `qa`. Treat a non-empty `skipped` as a
   blocker.
5. **A partly skipped test.** `a_ci_project_needs_gh_and_a_synced_state_to_install` skips its second half when `gh`
   is not in `/usr/bin:/bin`. It runs on the GitHub runner, so CI covers it; make it explicit (ignored test or a
   stand-in `gh`) so a pass never means "skipped".

## For the rollout (AC33)

The live check is the human's: the three facts of "The `ci-gate` role and agent", or the fallback recorded in ADR
0017 together with proof that Multica does not post the model's reply. Until it passes, the fallback (N3) is
unverified.
